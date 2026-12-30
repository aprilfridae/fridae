//! Pull requests: how finished work reaches a project's main branch (2026-12-22, the user: "make the program by default
//! switch to a PR workflow ... each worktree is PR'd into main instead of just pushed automatically").
//!
//! - Work on a branch of its own (a chat's worktree, a queued or scheduled job's) ends in a request into the branch it
//!   was made from. The chat's AI opens it with the `pull_request` tool when the work is done, or the user does from the
//!   chat's branch menu. Nothing goes into the main branch but by merging one.
//! - It is on GitHub when the project is (`github::home_of`), else kept here with the same steps: Merge then makes an
//!   ordinary merge commit in the project.
//! - `work/pulls.json` notes what was opened and from which chat. GitHub is asked for the rest (state, checks,
//!   conflicts) when a page looks, and every few minutes while a request is open (`start_watcher`).
//! - Once merged, here or on GitHub's own page, the project's copy of the base branch catches up when nothing in the way
//!   would be lost, and the chat's worktree moves on to it, so what the chat does next is a new request.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    prelude::Fields,
    agents::{self, BUS},
    chat_tree,
    github::{self, Home, Place},
    paths, projects, store_util,
};

/// How long what GitHub said is used before it is asked again (a page that looks asks every few seconds).
const KEEP: Duration = Duration::from_secs(8);
/// Checks take a moment to appear after a push: until then a request without any is not called ready.
const CHECKS_APPEAR: u64 = 60;
/// The same in a repository that runs checks: a busy one can keep them waiting.
const CHECKS_APPEAR_LATE: u64 = 600;
const WATCH_TICK: Duration = Duration::from_secs(15);
const WATCH_SOON: Duration = Duration::from_secs(45);
const WATCH_LATER: Duration = Duration::from_secs(300);
/// Requests noted, and how many ended ones a project's list shows.
const NOTED_MOST: usize = 500;
const ENDED_SHOWN: usize = 6;

/// Whether finished work goes through a pull request: the default, and the user's to change in Settings, Workspaces.
pub fn on() -> bool { paths::pulls_on() }

/// The work a request sends: a branch, where it is checked out and the chat it is from.
#[derive(Clone, Debug)]
pub struct Work {
    /// The project's folder: its repository and its link to GitHub.
    pub project: String,
    /// The checkout the branch is in.
    pub dir: PathBuf,
    pub branch: String,
    pub base: String,
    pub chat: String,
    /// The chat's name, for a request that is given no title.
    pub name: String,
    /// The checkout is this work's alone, so what is not committed there yet goes into the request too.
    pub own: bool,
}

/// One request, as Fridae notes it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pull {
    pub project: String,
    pub chat: String,
    pub branch: String,
    /// The branch it goes into, by its name where the request is, and by its name in the project (`main` and `master`).
    pub base: String,
    pub onto: String,
    pub number: u64,
    /// "owner/name" on GitHub; empty for a request kept here.
    pub repo: String,
    pub url: String,
    pub title: String,
    pub body: String,
    /// open, merged or closed
    pub state: String,
    /// The commit it was last sent with.
    pub head: String,
    /// It is from someone else's copy of the repository: its branch is not one here, whatever its name.
    pub fork: bool,
    /// Merge it once its checks pass: the user pressed Merge while they ran.
    pub auto: bool,
    /// The one commit that may merge by itself: a bot asked for the merge, and the user said yes to what was there then.
    /// Empty when they pressed Merge themselves.
    pub only: String,
    pub opened: u64,
    pub updated: u64,
    pub ended: u64,
    /// Once merged on GitHub: the base's commit that has the merge, when this computer has it ("-" when it needn't).
    pub tip: String,
    /// Why it did not merge by itself although its checks passed, in GitHub's words.
    pub held: String,
    /// Where it stood when last looked at, for the chat's chip (`step_of`).
    pub step: String,
    pub say: String,
}

impl Pull {
    fn open(&self) -> bool { self.state == "open" }
    fn here(&self) -> bool { self.repo.is_empty() }
    /// Merged on GitHub lately, and the project here could not be brought up to date yet.
    fn away(&self) -> bool { self.state == "merged" && !self.here() && self.tip.is_empty() && now().saturating_sub(self.ended) < 86_400 }
}

// ----------------------------------------------------------------------------------------------- what is noted

static BOOK: LazyLock<Mutex<Vec<Pull>>> = LazyLock::new(|| Mutex::new(store_util::read_json_or_default(&book_file())));

fn book_file() -> PathBuf { paths::work("pulls.json") }

/// Reads the noted requests. Like `book`, never held while git, GitHub or a chat is waited for.
fn noted<R>(f: impl FnOnce(&[Pull]) -> R) -> R { f(&BOOK.lock().unwrap_or_else(|e| e.into_inner())) }

/// Changes the noted requests, and saves them when something did.
fn book<R>(f: impl FnOnce(&mut Vec<Pull>) -> R) -> R {
    let mut all = BOOK.lock().unwrap_or_else(|e| e.into_inner());
    let was = all.clone();
    let out = f(&mut all);
    if *all != was {
        if all.len() > NOTED_MOST {
            let mut ended: Vec<u64> = all.iter().filter(|p| !p.open()).map(|p| p.ended).collect();
            ended.sort_unstable();
            let before = ended.get(all.len() - NOTED_MOST).copied().unwrap_or(0);
            all.retain(|p| p.open() || p.ended >= before);
        }
        let text = serde_json::to_vec(&*all).unwrap_or_default();
        if let Err(e) = paths::write_atomic_file(&book_file(), &text, true) { eprintln!("[pulls] could not save the requests: {e}"); }
    }
    out
}

fn same(a: &str, b: &str) -> bool { projects::same(a, b) }

/// Keep the issue link after a merged worktree is put away. Never use another chat's branch by name.
pub(crate) fn job_pull(project:&str, chat:&str, branch:&str) -> Value {
    if chat.is_empty() { return Value::Null; }
    noted(|all| all.iter().filter(|p| p.chat==chat && !p.fork && same(&p.project,project) && (branch.is_empty() || branch==p.branch))
        .max_by_key(|p| (p.open(),p.ended,p.opened))
        .map_or(Value::Null, |p| json!({"branch":p.branch,"number":p.number,"url":p.url,"state":p.state})))
}

/// The open request from a branch, else the last one that ended.
fn of_branch(project: &str, branch: &str) -> Option<Pull> {
    noted(|all| {
        let mine = |p: &&Pull| p.branch == branch && !p.fork && same(&p.project, project);
        all.iter().filter(mine).max_by_key(|p| (p.open(), p.ended, p.opened)).cloned()
    })
}

fn change(p: &Pull, f: impl FnOnce(&mut Pull)) -> Option<Pull> {
    let (changed, now) = book(|all| {
        let it = all.iter_mut().find(|x| x.number == p.number && x.repo == p.repo && same(&x.project, &p.project))?;
        let was = it.clone();
        f(it);
        Some((*it != was, it.clone()))
    })?;
    if changed { announce(&now); }
    Some(now)
}

/// Pages showing the project's requests look again, and the branch chip of the chat it is from follows.
fn announce(p: &Pull) {
    BUS.put("pulls", json!({"project": p.project}));
    agents::pull_changed(&p.project, &p.branch);
}

/// What a chat's chip shows of its branch's request, from what is noted: nothing is asked.
pub fn brief(project: &str, branch: &str) -> Value {
    match of_branch(project, branch) {
        None => Value::Null,
        Some(p) => json!({
            "number": p.number, "title": p.title, "repo": p.repo, "url": p.url, "base": p.base, "state": p.state,
            "step": p.step, "say": p.say, "auto": p.auto, "held": p.held, "head": p.head,
        }),
    }
}

/// One project's requests are opened, merged and closed one at a time (its chats finish when they like).
fn lock_of(what: &str, project: &str) -> Arc<Mutex<()>> {
    static LOCKS: LazyLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = LazyLock::new(Default::default);
    LOCKS.lock().unwrap_or_else(|e| e.into_inner()).entry(format!("{what} {project}")).or_default().clone()
}

// ------------------------------------------------------------------------------------------------- git, here

fn line(dir: &Path, args: &[&str]) -> Option<String> {
    let (ok, out) = projects::git_in(dir, args);
    ok.then(|| out.trim().to_string()).filter(|s| !s.is_empty())
}

fn commit_of(dir: &Path, rev: &str) -> Option<String> { line(dir, &["rev-parse", "--verify", "--quiet", &format!("{rev}^{{commit}}")]) }

fn count(dir: &Path, range: &str) -> u64 { line(dir, &["rev-list", "--count", range]).and_then(|n| n.parse().ok()).unwrap_or(0) }

/// The folder a branch is checked out in: the project's own for its main branch, as a rule.
fn checked_out(dir: &Path, branch: &str) -> Option<PathBuf> {
    let (ok, list) = projects::git_in(dir, &["worktree", "list", "--porcelain"]);
    let want = format!("branch refs/heads/{branch}");
    let mut at = None;
    for l in list.lines().filter(|_| ok) {
        if let Some(path) = l.strip_prefix("worktree ") { at = Some(PathBuf::from(path)); }
        if l == want { return at.filter(|p| p.is_dir()); }
    }
    None
}

/// The branch work goes into when nothing says which: the one GitHub calls the default, else main or master.
pub fn default_branch(dir: &Path) -> Option<String> {
    ["origin", "github"].iter()
        .find_map(|r| line(dir, &["symbolic-ref", "--short", "-q", &format!("refs/remotes/{r}/HEAD")]).and_then(|b| b.strip_prefix(&format!("{r}/")).map(str::to_string)))
        .into_iter().chain(["main", "master"].map(String::from))
        .find(|b| chat_tree::branch_exists(dir, b))
}

/// A checkout Fridae made for a queued or scheduled job: the project it is of, the job's branch, and the branch the
/// project has checked out, which the job started from.
pub fn job_tree(folder: &Path) -> Option<(PathBuf, String, String)> {
    if !folder.join(".git").is_file() { return None; }
    let common = line(folder, &["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
    let own = line(folder, &["rev-parse", "--absolute-git-dir"])?;
    let (common, own) = (chat_tree::canon(Path::new(&common)), chat_tree::canon(Path::new(&own)));
    let branch = line(folder, &["symbolic-ref", "--short", "-q", "HEAD"])?;
    if common == own || !branch.starts_with(github::OWN_BRANCHES) { return None; }
    let project = PathBuf::from(github::project_at(common.parent()?)?);
    let base = line(&project, &["symbolic-ref", "--short", "-q", "HEAD"]).filter(|b| *b != branch).or_else(|| default_branch(&project))?;
    Some((project, branch, base))
}

/// What merging `branch` into `base` comes to, with no file touched: its tree, or the files that conflict. None when this
/// git is too old to say (before 2.38).
fn merged(dir: &Path, base: &str, branch: &str) -> Option<Result<String, Vec<String>>> {
    let (clean, out) = projects::git_in(dir, &["merge-tree", "--write-tree", "--name-only", "--no-messages", base, branch]);
    let mut lines = out.lines();
    let tree = lines.next().unwrap_or("").trim().to_string();
    if tree.len() < 40 || !tree.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
    Some(if clean { Ok(tree) } else { Err(lines.take_while(|l| !l.is_empty()).map(str::to_string).collect()) })
}

// -------------------------------------------------------------------------------------------------- where it stands

#[derive(Default)]
struct Checks {
    total: usize,
    done: usize,
    failed: Vec<String>,
    /// This sign-in may not read them: nothing is known, which is not the same as none.
    unread: bool,
}

/// A commit's checks as GitHub's rollup lists them: apps' check runs and older commit statuses.
fn checks_of(node: &Value) -> Checks {
    let mut c = Checks::default();
    let contexts = &node["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"];
    for x in contexts["nodes"].as_array().into_iter().flatten() {
        let run = x["__typename"] == "CheckRun";
        let name = store_util::sanitize_single_line(x[if run { "name" } else { "context" }].as_str().unwrap_or("check"), 120);
        let word = x[if run { "conclusion" } else { "state" }].as_str().unwrap_or("");
        let state = if (run && x["status"] != "COMPLETED") || matches!(word, "PENDING" | "EXPECTED") {
            "running"
        } else if matches!(word, "SUCCESS" | "NEUTRAL" | "SKIPPED") {
            "passed"
        } else {
            "failed"
        };
        c.total += 1;
        if state != "running" { c.done += 1; }
        if state == "failed" { c.failed.push(name); }
    }
    c.total = c.total.max(contexts["totalCount"].as_u64().unwrap_or(0) as usize);
    c
}

/// Where a request stands and the words for it, for the page and the AIs alike. `ready` is the only step a plain Merge
/// goes ahead from.
fn step_of(state: &str, draft: bool, mergeable: &str, review: &str, checks: &Checks, just_sent: bool, base: &str) -> (&'static str, String) {
    let plural = |n: usize, what: &str| if n == 1 { format!("1 {what}") } else { format!("{n} {what}s") };
    match state {
        "merged" => return ("merged", format!("Merged into {base}")),
        "closed" => return ("closed", "Closed without merging".into()),
        _ => {}
    }
    if draft { return ("draft", "Still a draft".into()); }
    if mergeable == "CONFLICTING" { return ("conflicts", format!("Conflicts with {base}")); }
    if !checks.failed.is_empty() { return ("failing", format!("{} failed", plural(checks.failed.len(), "check"))); }
    if checks.done < checks.total { return ("running", format!("{} of {} done", checks.done, plural(checks.total, "check"))); }
    if review == "CHANGES_REQUESTED" { return ("changes", "Its review asked for changes".into()); }
    if review == "REVIEW_REQUIRED" { return ("review", "Needs an approving review".into()); }
    if checks.unread { return ("review", "Its checks can't be read with this GitHub sign-in".into()); }
    if mergeable == "UNKNOWN" || (just_sent && checks.total == 0) { return ("waiting", "Waiting for GitHub's checks".into()); }
    ("ready", match checks.total { 0 => "Ready to merge".into(), 1 => "Its check passed".into(), n => format!("All {n} checks passed") })
}

fn seconds(v: &Value) -> u64 { v.as_str().and_then(|s| utc_seconds(s)).unwrap_or(0) }

/// Seconds since 1970 of GitHub's times (`2026-12-22T08:31:20Z`).
fn utc_seconds(s: &str) -> Option<u64> {
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let (y, m, d, h, mi, sec) = (n(0, 4)?, n(5, 7)?, n(8, 10)?, n(11, 13)?, n(14, 16)?, n(17, 19)?);
    let (y2, m2) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + (153 * m2 + 2) / 5 + d - 1 - 719_468;
    u64::try_from(days * 86_400 + h * 3_600 + mi * 60 + sec).ok()
}

/// A request as the page shows it, from GitHub's answer.
fn from_github(n: &Value, repo: &str, unread: bool, appear: u64) -> Value {
    let state = match n["state"].as_str() { Some("MERGED") => "merged", Some("CLOSED") => "closed", _ => "open" };
    let text = |k: &str| n[k].as_str().unwrap_or("").to_string();
    let c = Checks { unread, ..checks_of(n) };
    let base = text("baseRefName");
    let just_sent = now().saturating_sub(seconds(&n["updatedAt"])) < appear;
    let (step, say) = step_of(state, n["isDraft"] == true, n["mergeable"].as_str().unwrap_or(""), n["reviewDecision"].as_str().unwrap_or(""), &c, just_sent, &base);
    json!({
        "number": n["number"], "title": text("title"), "body": text("body"), "repo": repo,
        "url": n["url"].as_str().filter(|u| u.starts_with(&format!("{}/", github::web_base()))).unwrap_or(""),
        "state": state, "step": step, "say": say, "branch": text("headRefName"), "base": base, "head": text("headRefOid"),
        "author": n["author"]["login"].as_str().unwrap_or(""), "fork": n["isCrossRepository"] == true,
        "opened": seconds(&n["createdAt"]), "updated": seconds(&n["updatedAt"]),
        "ended": seconds(&n["mergedAt"]).max(seconds(&n["closedAt"])),
        "commits": n["commits"]["totalCount"], "files": n["changedFiles"], "add": n["additions"], "del": n["deletions"],
        "checks": {"done": c.done, "total": c.total, "failed": c.failed, "readable": !unread,
            "green": n["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"].items("nodes")
                .any(|v| v["conclusion"] == "SUCCESS" || v["state"] == "SUCCESS")},
        "auto": false, "held": "", "chat": "",
    })
}

/// A request kept here, as the page shows it. It holds what was there when it was opened or last updated, as on GitHub:
/// what its chat commits afterwards waits for the next update. Merged some other way (git, by hand) counts as merged; one
/// whose branch is gone is closed.
fn from_here(p: &Pull) -> (Value, Pull) {
    let dir = Path::new(&p.project);
    let mut p = p.clone();
    let (mut files, base) = (Vec::new(), format!("refs/heads/{}", p.onto));
    if p.open() {
        if projects::git_in(dir, &["merge-base", "--is-ancestor", &p.head, &base]).0 {
            (p.state, p.ended) = ("merged".into(), now());
        } else if !chat_tree::branch_exists(dir, &p.branch) && commit_of(dir, "HEAD").is_some() {
            (p.state, p.ended) = ("closed".into(), now());
        } else {
            files = merged(dir, &base, &p.head).and_then(Result::err).unwrap_or_default();
        }
    }
    let (step, say) = step_of(&p.state, false, if files.is_empty() { "" } else { "CONFLICTING" }, "", &Checks::default(), false, &p.base);
    (p.step, p.say) = (step.into(), say);
    let mut v = from_note(&p);
    v["conflicts"] = json!(files);
    // (what a merged one changed is in the project's history; asking git for it here would compare it with itself)
    if p.open() {
        let stat = line(dir, &["diff", "--shortstat", &format!("{base}...{}", p.head)]).unwrap_or_default();
        let n = |word: &str| stat.split(", ").find(|s| s.contains(word)).and_then(|s| s.split_whitespace().next()).and_then(|n| n.parse::<u64>().ok()).unwrap_or(0);
        (v["files"], v["add"], v["del"], v["commits"]) = (json!(n("file")), json!(n("insertion")), json!(n("deletion")), json!(count(dir, &format!("{base}..{}", p.head))));
    }
    (v, p)
}

/// A request from the note alone.
fn from_note(p: &Pull) -> Value {
    json!({
        "number": p.number, "title": p.title, "body": p.body, "repo": p.repo, "url": p.url, "state": p.state, "step": p.step, "say": p.say,
        "branch": p.branch, "base": p.base, "head": p.head, "author": "", "fork": p.fork, "opened": p.opened, "updated": p.updated, "ended": p.ended,
        "checks": {"done": 0, "total": 0, "failed": []}, "auto": p.auto, "held": p.held, "chat": p.chat,
    })
}

fn now() -> u64 { paths::now_secs() as u64 }

// ------------------------------------------------------------------------------------------------ asking GitHub

struct Seen {
    at: Instant,
    method: &'static str,
    total: u64,
    pulls: Vec<Value>,
}

static SEEN: LazyLock<Mutex<HashMap<String, Arc<Seen>>>> = LazyLock::new(Default::default);

pub(crate) fn observed(project: &str, number: u64, repo: &str) -> Option<Value> {
    last_seen(project)?.pulls.iter().find(|x| x.uint("number") == number && x["repo"] == repo).cloned()
}

fn last_seen(project: &str) -> Option<Arc<Seen>> { SEEN.lock().unwrap_or_else(|e| e.into_inner()).get(project).cloned() }

/// What GitHub says of a project's requests now (or said in the last few seconds, unless `fresh`). The notes follow it,
/// and one that was merged on GitHub's own page is finished here as if Merge had been pressed in Fridae.
fn ask(project: &str, place: &Place, fresh: bool) -> Result<Arc<Seen>, String> {
    let lock = lock_of("ask", project);
    let _one = lock.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = last_seen(project).filter(|s| !fresh && s.at.elapsed() < KEEP) { return Ok(s); }
    let ours: Vec<u64> = noted(|all| all.iter().filter(|p| p.open() && p.repo == place.repo && same(&p.project, project)).map(|p| p.number).collect());
    let v = place.pulls(&ours)?;
    let mut nodes: Vec<&Value> = v["pullRequests"]["nodes"].as_array().into_iter().flatten().collect();
    let listed: Vec<u64> = nodes.iter().filter_map(|x| x["number"].as_u64()).collect();
    nodes.extend(ours.iter().filter(|n| !listed.contains(n)).map(|n| &v[format!("p{n}")]).filter(|x| x["number"].is_u64()));
    let checked = v["defaultBranchRef"]["target"]["statusCheckRollup"].is_object() || nodes.iter().any(|n| checks_of(n).total > 0);
    let appear = if checked { CHECKS_APPEAR_LATE } else { CHECKS_APPEAR };
    let mut pulls: Vec<Value> = nodes.into_iter().map(|n| from_github(n, &place.repo, v["checksUnread"] == true, appear)).collect();
    let (mut over, mut late) = (Vec::new(), 0);
    for x in &mut pulls {
        let Some(note) = note_for(project, x) else { continue };
        let (s, mut merged) = (|k: &str| x[k].as_str().unwrap_or("").to_string(), false);
        let kept = change(&note, |p| {
            // it ended here a moment ago, and GitHub answered before that (its own times say so: ours may differ)
            if p.state == "merged" || p.state == "closed" && s("state") == "open" && x["updated"].as_u64() < Some(p.ended) { return; }
            let was = p.open();
            (p.title, p.body, p.base, p.url) = (s("title"), s("body"), s("base"), s("url"));
            (p.state, p.step, p.say, p.head) = (s("state"), s("step"), s("say"), s("head"));
            if p.auto && !p.only.is_empty() && p.only != p.head { (p.auto, p.held) = (false, NEWER.into()); p.only.clear(); }
            if p.open() { p.ended = 0; }
            if was && !p.open() { (p.ended, p.auto, merged) = (x["ended"].as_u64().unwrap_or_else(now), false, p.state == "merged"); }
        }).unwrap_or(note);
        if kept.state != s("state") {
            (*x, late) = (from_note(&kept), late + 1);
            continue;
        }
        (x["auto"], x["held"], x["chat"]) = (json!(kept.auto), json!(kept.held), json!(kept.chat));
        if merged { over.push(kept); }
    }
    // in a repository the user can't merge in (a clone of someone's project) everyone else's requests are no list for here
    let mut total = v["pullRequests"]["totalCount"].as_u64().unwrap_or(0).saturating_sub(late);
    if !matches!(v["viewerPermission"].as_str(), Some("ADMIN" | "MAINTAIN" | "WRITE")) {
        pulls.retain(|x| note_for(project, x).is_some());
        total = pulls.iter().filter(|x| x["state"] == "open").count() as u64;
    }
    let method = if v["mergeCommitAllowed"] == true { "merge" } else if v["squashMergeAllowed"] == true { "squash" } else { "rebase" };
    let seen = Arc::new(Seen { at: Instant::now(), method, total, pulls });
    SEEN.lock().unwrap_or_else(|e| e.into_inner()).insert(project.to_string(), seen.clone());
    drop(_one);
    for row in &seen.pulls { crate::manager::verify::observed(row); }
    for p in over {
        let place = place.clone();
        let finish = move || { after_merge(&p, Some(&place), None); };
        if cfg!(test) { finish() } else { thread::spawn(finish); }
    }
    Ok(seen)
}

/// A note for a request that has none: one opened on GitHub's page, or by someone else.
fn as_note(project: &str, v: &Value) -> Pull {
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    Pull {
        project: project.into(), branch: s("branch"), base: s("base"), onto: s("base"), number: v["number"].as_u64().unwrap_or(0), repo: s("repo"), url: s("url"), title: s("title"),
        body: s("body"), head: s("head"), fork: v["fork"] == true, state: s("state"), step: s("step"), say: s("say"), opened: v["opened"].as_u64().unwrap_or(0), ..Pull::default()
    }
}

/// The note of a request GitHub listed: by its number.
fn note_for(project: &str, x: &Value) -> Option<Pull> {
    noted(|all| all.iter().find(|p| x["number"] == p.number && x["repo"] == p.repo.as_str() && same(&p.project, project)).cloned())
}

/// A project's requests for the page and the tool: the open ones, newest first, and the last few that ended.
pub fn list(project: &str, fresh: bool) -> Value {
    if !github::known_project(project) { return json!({"ok": false, "error": "That folder is not one of your projects."}); }
    let place = github::place_of(project);
    let (seen, error) = match place.as_ref().map(|p| ask(project, p, fresh)) {
        None => (None, String::new()),
        Some(Ok(s)) => (Some(s), String::new()),
        Some(Err(why)) => (last_seen(project), why),
    };
    let (mut open, mut ended): (Vec<Value>, Vec<Value>) = (Vec::new(), Vec::new());
    for p in noted(|all| all.iter().filter(|p| same(&p.project, project)).cloned().collect::<Vec<_>>()) {
        if p.here() && p.open() {
            let (v, looked) = from_here(&p);
            let mut by_hand = false;
            let kept = change(&p, |x| if x.open() {
                by_hand = looked.state == "merged";
                (x.state, x.ended, x.step, x.say) = (looked.state.clone(), looked.ended, looked.step.clone(), looked.say.clone());
            }).unwrap_or(looked);
            if by_hand { after_merge(&kept, None, None); }
            if kept.open() { open.push(v) } else { ended.push(from_note(&kept)) }
        } else if !p.open() {
            ended.push(from_note(&p));
        } else if seen.as_ref().is_none_or(|s| !s.pulls.iter().any(|x| x["number"] == p.number)) {
            open.push(from_note(&p)); // GitHub can't be asked right now
        }
    }
    let mut more = 0;
    if let Some(s) = &seen {
        let there: Vec<Value> = s.pulls.iter().filter(|x| x["state"] == "open").cloned().collect();
        more = s.total.saturating_sub(there.len() as u64);
        open.extend(there);
    }
    open.sort_by_key(|v| std::cmp::Reverse(v["opened"].as_u64()));
    ended.sort_by_key(|v| std::cmp::Reverse(v["ended"].as_u64()));
    ended.truncate(ENDED_SHOWN);
    let (count, repo) = (open.len() as u64 + more, place.map(|p| p.repo).unwrap_or_default());
    let pulls = [open, ended].concat();
    json!({"ok": true, "repo": repo, "error": error, "open": count, "more": more, "pulls": pulls})
}

// ------------------------------------------------------------------------------------------------------ opening

/// Text for a request, which other people may read: no secret Fridae knows, and no path to the user's home folder.
fn for_others(text: &str) -> String {
    let home = paths::home_dir().display().to_string();
    let text = if home.len() > 3 { text.replace(&home, "~") } else { text.to_string() };
    crate::compact::mask(&text)
}

/// Opens the work's request, or brings the open one up to date: what is left uncommitted in its own checkout is committed,
/// the branch goes up, and the request takes the title and description when they are given. `by_user`: their own press.
pub fn open(w: &Work, title: &str, body: &str, by_user: bool) -> Result<Value, String> {
    let lock = lock_of("change", &w.project);
    let _one = lock.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Path::new(&w.project);
    let known = of_branch(&w.project, &w.branch).filter(Pull::open);
    let first = |options: [&str; 3]| options.into_iter().find(|t| !t.trim().is_empty()).unwrap_or("").to_string();
    let (new_title, new_body) = (store_util::sanitize_single_line(&for_others(title), 200), for_others(body));
    let was = known.clone().unwrap_or_default();
    let title = first([&new_title, &was.title, &store_util::sanitize_single_line(&for_others(&w.name), 200)]);
    let title = if title.is_empty() { format!("Changes from {}", w.branch) } else { title };
    if w.own { chat_tree::commit_in(&w.dir, &title)?; }
    if commit_of(dir, &chat_tree::tip_of(dir, &w.base)).is_none() { return Err(format!("The project has no {} branch to propose this to.", w.base)); }
    let commits = chat_tree::ahead_of(dir, &w.base, &format!("refs/heads/{}", w.branch)).ok_or("Fridae could not read the branch to send.")?;
    if commits.is_empty() { return Err(format!("There is nothing on {} that {} doesn't have yet.", w.branch, w.base)); }
    let commits = commits.into_iter().take(50).collect::<Vec<_>>().join("\n");
    let body = store_util::clamp_chars(&first([&new_body, &was.body, &commits]), 60_000);
    let head = commit_of(dir, &format!("refs/heads/{}", w.branch)).ok_or("Fridae could not read the branch to send.")?;
    let mut p = Pull {
        project: w.project.clone(), chat: w.chat.clone(), branch: w.branch.clone(), base: w.base.clone(), onto: w.base.clone(), title, body, head,
        state: "open".into(), opened: known.as_ref().map_or_else(now, |k| k.opened), updated: now(), ..Pull::default()
    };
    let (note, said) = match github::home_of(&w.project, &w.branch, by_user)? {
        Home::GitHub(place) => {
            let secrets = chat_tree::secret_files_on(&w.dir, &w.branch)?;
            if !secrets.is_empty() {
                return Err(format!("Nothing was sent. The branch has files that may hold secrets: {}. Take them out of the branch's history and list them in .gitignore, then try again.", secrets.join(", ")));
            }
            let mut tries = 0;
            let o = loop {
                match place.request(dir, &p.branch, &w.base, (&p.title, &p.body), (&new_title, &new_body)) {
                    // another computer's chat that began with the same words has that name there: this one takes the next
                    Err(why) if w.own && tries < 5 && why == github::taken(&p.branch) => {
                        let name = chat_tree::rename_branch(&w.dir, &p.branch).ok_or(why)?;
                        agents::branch_renamed(&w.project, &p.branch, &name);
                        (p.branch, tries) = (name, tries + 1);
                    }
                    sent => break sent?,
                }
            };
            (p.repo, p.number, p.url, p.base) = (place.repo.clone(), o.number, o.url.unwrap_or_default(), o.base);
            (p.step, p.say) = ("waiting".into(), "Waiting for GitHub's checks".into());
            SEEN.lock().unwrap_or_else(|e| e.into_inner()).remove(&w.project);
            (String::new(), o.text)
        }
        Home::Here(why) => {
            p.number = known.as_ref().filter(|k| k.here()).map(|k| k.number)
                .unwrap_or_else(|| noted(|all| all.iter().filter(|x| x.here() && same(&x.project, &w.project)).map(|x| x.number).max().unwrap_or(0) + 1));
            p = from_here(&p).1;
            let said = if known.is_some() { format!("Pull request #{} has the new commits now.", p.number) } else { format!("Opened pull request #{}, kept in Fridae.", p.number) };
            (why, said)
        }
    };
    book(|all| {
        // (one kept here goes to GitHub with the project)
        all.retain(|x| !(same(&x.project, &p.project) && ((x.open() && x.branch == p.branch) || (x.number == p.number && x.repo == p.repo))));
        all.push(p.clone());
    });
    announce(&p);
    wake();
    let mut v = if p.here() { from_here(&p).0 } else { from_note(&p) };
    (v["said"], v["note"]) = (json!(said), json!(note));
    Ok(v)
}

// ------------------------------------------------------------------------------------------------------ merging

/// Which request: by its number (GitHub's, or one kept here), else the one from a branch.
pub enum Which<'a> {
    Number(u64, Option<&'a str>),
    Branch(&'a str),
}

/// How far Merge may go: `when_ready` waits for checks that still run and merges then; `anyway` goes ahead although some
/// failed or a review asked for changes.
#[derive(Clone, Copy, Default)]
pub struct How {
    pub when_ready: bool,
    pub anyway: bool,
}

/// One request; `fresh` asks GitHub again however recently it was asked.
pub fn look(project: &str, which: &Which, fresh: bool) -> Result<Value, String> {
    let all = list(project, fresh);
    if all["ok"] != true { return Err(all["error"].as_str().unwrap_or("That project can't be read.").to_string()); }
    let fits = |v: &&Value| match which {
        Which::Number(n, repo) => v["number"] == *n && repo.is_none_or(|r| v["repo"] == r),
        Which::Branch(b) => v["branch"] == *b && v["fork"] != true,
    };
    if let Which::Number(n, None) = which && all["pulls"].as_array().into_iter().flatten().filter(fits).filter(|v| v["state"] == "open").count() > 1 {
        return Err(format!("There are two open requests #{n}: one on {}, one kept in Fridae. Say which with `keptIn`.", all["repo"].as_str().unwrap_or("GitHub")));
    }
    let found = all["pulls"].as_array().into_iter().flatten().filter(fits).max_by_key(|v| (v["state"] == "open", v["repo"] != "", v["ended"].as_u64())).cloned();
    if let Some(v) = found { return Ok(v); }
    // older than the few ended ones the list shows
    let older = noted(|b| b.iter().filter(|p| same(&p.project, project)).filter(|p| match which {
        Which::Number(n, repo) => p.number == *n && repo.is_none_or(|r| p.repo == r),
        Which::Branch(b) => p.branch == *b && !p.fork,
    }).max_by_key(|p| p.ended).map(from_note));
    older.ok_or_else(|| match (which, all["error"].as_str().filter(|e| !e.is_empty())) {
        (_, Some(why)) => why.to_string(),
        (Which::Number(n, _), None) => format!("There is no open pull request #{n} in this project."),
        (Which::Branch(b), None) => format!("There is no pull request from {b} yet."),
    })
}

const NEWER: &str = "New commits came in after you said yes to the merge.";

/// Merges a request into its base. `by`: the chat whose AI asked, when one did.
pub fn merge(project: &str, which: &Which, how: How, by: Option<&str>) -> Result<Value, String> { merge_of(project, which, how, by, None) }
/// The same, as long as the request still stands at the commit `head`, now and when it waits for its checks.
pub fn merge_only(project: &str, which: &Which, how: How, by: Option<&str>, head: &str) -> Result<Value, String> { merge_of(project, which, how, by, Some(head)) }

fn merge_of(project: &str, which: &Which, how: How, by: Option<&str>, only: Option<&str>) -> Result<Value, String> {
    let lock = lock_of("change", project);
    let _one = lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut v = look(project, which, true)?;
    let (step, say, base) = (v["step"].as_str().unwrap_or("").to_string(), v["say"].as_str().unwrap_or("").to_string(), v["base"].as_str().unwrap_or("").to_string());
    let number = v["number"].as_u64().unwrap_or(0);
    if v["state"] == "open" && only.is_some_and(|h| v["head"] != h) { return Err(format!("#{number} was not merged. {NEWER} Look at it again, then ask once more.")); }
    match step.as_str() {
        "merged" => { v["said"] = json!(format!("#{number} is merged already.")); return Ok(v); }
        "closed" => return Err(format!("#{number} was closed without merging. Open it again first.")),
        "draft" => return Err(format!("#{number} is still a draft on GitHub. Mark it ready for review there first.")),
        "conflicts" => {
            return Err(conflicting(number, &base, &v["conflicts"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>()));
        }
        "failing" if !how.anyway => return Err(format!("{say} on #{number}: {}.", v["checks"]["failed"].as_array().into_iter().flatten().filter_map(Value::as_str).take(8).collect::<Vec<_>>().join(", "))),
        "changes" | "review" if !how.anyway => return Err(format!("#{number} isn't merged. {say}. Look at it on GitHub.")),
        "running" | "waiting" if !how.anyway => {
            if !how.when_ready { return Err(format!("The checks on #{number} are still running ({say}). Merge it when they pass.")); }
            // (one opened elsewhere is noted from now on, so that this is remembered)
            let p = note_for(project, &v).unwrap_or_else(|| {
                let p = as_note(project, &v);
                book(|all| all.push(p.clone()));
                p
            });
            change(&p, |p| { p.auto = true; p.held.clear(); p.only = only.unwrap_or("").into(); });
            wake();
            (v["auto"], v["said"]) = (json!(true), json!(format!("#{number} merges by itself when its checks pass.")));
            return Ok(v);
        }
        _ => {}
    }
    let place = if v["repo"] == "" { None } else { github::place_of(project).filter(|p| v["repo"] == p.repo.as_str()) };
    let note = note_for(project, &v);
    let p = note.clone().unwrap_or_else(|| as_note(project, &v));
    match &place {
        Some(place) => {
            let method = last_seen(project).map_or("merge", |s| s.method);
            place.merge(number, v["head"].as_str().unwrap_or(""), method)?;
            SEEN.lock().unwrap_or_else(|e| e.into_inner()).remove(project);
        }
        None if v["repo"] == "" => merge_here(&p)?,
        None => return Err("Connect GitHub first: Setup, Connections.".into()),
    }
    let done = |x: &mut Pull| {
        (x.state, x.step, x.say, x.ended, x.auto) = ("merged".into(), "merged".into(), format!("Merged into {}", x.base), now(), false);
        x.held.clear();
    };
    let p = match note { Some(n) => change(&n, done).unwrap_or(p), None => { let mut p = p; done(&mut p); BUS.put("pulls", json!({"project": project})); p } };
    let left = after_merge(&p, place.as_ref(), by);
    for (k, x) in [("state", json!("merged")), ("step", json!("merged")), ("say", json!(p.say)), ("ended", json!(p.ended)), ("auto", json!(false)), ("note", json!(left)), ("said", json!(format!("Merged #{number} into {base}.")))] { v[k] = x; }
    Ok(v)
}

fn conflicting(number: u64, base: &str, files: &[&str]) -> String {
    let which = if files.is_empty() { String::new() } else { format!(" in {}", files.iter().take(8).copied().collect::<Vec<_>>().join(", ")) };
    format!("#{number} conflicts with {base}{which}. Bring {base} into its branch, settle the conflicts there and update the request.")
}

/// A request kept here becomes a merge commit on its base, in whichever folder has that branch checked out, or without a
/// checkout when none has. The commit is made beside the files, and the folder then takes one step forward to it: git
/// refuses that when changes nobody has committed are in the way, and touches none of them. (`git merge` by itself puts
/// all such changes away and writes them again, also when it refuses in the end.)
fn merge_here(p: &Pull) -> Result<(), String> {
    let dir = Path::new(&p.project);
    let message = format!("Merge #{}: {}\n\n{}", p.number, p.title, p.body);
    let base = format!("refs/heads/{}", p.onto);
    let head = commit_of(dir, &p.head).ok_or("The request's commits are gone.")?;
    let was = commit_of(dir, &base).ok_or_else(|| format!("The project has no {} branch any more.", p.onto))?;
    if rebasing(dir, &p.onto) { return Err(format!("The project's folder is in the middle of a rebase of {}. Finish that first, then merge.", p.onto)); }
    let at = checked_out(dir, &p.onto);
    for (mark, what) in [("MERGE_HEAD", "a merge"), ("CHERRY_PICK_HEAD", "a cherry-pick")] {
        if at.as_ref().is_some_and(|at| projects::git_in(at, &["rev-parse", "--verify", "--quiet", mark]).0) {
            return Err(format!("The project's folder is in the middle of {what}. Finish that first, then merge."));
        }
    }
    let made = match merged(dir, &was, &head) {
        Some(Ok(tree)) => match chat_tree::git_as(dir, &["commit-tree", &tree, "-p", &was, "-p", &head, "-m", &message]) {
            (true, made) => Some(made.trim().to_string()),
            (false, why) => return Err(format!("Git could not make the merge: {}", store_util::sanitize_single_line(&why, 200))),
        },
        Some(Err(files)) => return Err(conflicting(p.number, &p.onto, &files.iter().map(String::as_str).collect::<Vec<_>>())),
        None => None,
    };
    let Some(at) = at else {
        let made = made.ok_or_else(|| format!("Git could not merge it into {}. Check that branch out in the project, then merge again.", p.onto))?;
        return if projects::git_in(dir, &["update-ref", &base, &made, &was]).0 { Ok(()) } else { Err(format!("Git could not move {} to the merge.", p.onto)) };
    };
    let covered = chat_tree::covered(&at, "HEAD", made.as_deref().unwrap_or(&head));
    if !covered.is_empty() { return Err(unkept(&covered, "merge")); }
    let (ok, why) = match &made {
        Some(made) => projects::git_in(&at, &["merge", "--ff-only", "--no-autostash", "-q", made]),
        // (a git that can't make it beside the files is one that doesn't put them away either)
        None => chat_tree::git_as(&at, &["merge", "--no-ff", "--no-edit", "--no-autostash", "-m", &message, &head]),
    };
    if ok { return Ok(()); }
    if projects::git_in(&at, &["rev-parse", "--verify", "--quiet", "MERGE_HEAD"]).0 { let _ = projects::git_in(&at, &["merge", "--abort"]); }
    Err(in_the_way(&why).unwrap_or_else(|| {
        let last = why.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
        format!("Git could not merge it into {}: {}", p.onto, store_util::clamp_chars(last, 200))
    }))
}

/// A rebase of `branch` under way in the project's folder. Git calls that folder detached until it is over.
fn rebasing(dir: &Path, branch: &str) -> bool {
    ["rebase-merge/head-name", "rebase-apply/head-name"].iter().any(|f| {
        let file = line(dir, &["rev-parse", "--path-format=absolute", "--git-path", f]);
        file.and_then(|f| std::fs::read_to_string(f).ok()).is_some_and(|name| name.trim() == format!("refs/heads/{branch}"))
    })
}

/// Files of the user's own where the merge adds some: git would write over the ignored ones without a word.
fn unkept(files: &[String], then: &str) -> String {
    format!("The project's folder has files of its own, not kept in git, where the merge adds some: {}. Move or rename them, then {then}.", files.iter().take(8).map(String::as_str).collect::<Vec<_>>().join(", "))
}

/// Git's refusal over files with changes nobody has committed, in plain words.
fn in_the_way(why: &str) -> Option<String> {
    let files: Vec<&str> = why.lines().skip_while(|l| !l.contains("would be overwritten by merge")).skip(1).take_while(|l| l.starts_with(['\t', ' '])).map(str::trim).take(8).collect();
    (!files.is_empty()).then(|| format!("The project's folder has changes in the way that aren't committed: {}. Commit or undo them, then merge.", files.join(", ")))
}

/// What follows a merge: the branch goes from GitHub, the project's own copy of the base catches up, and the chat it came
/// from moves on. What could not be done, in words; empty when all of it was. Done again later when GitHub could not be
/// reached for it (`watch`): until the merge itself is here, nothing in the chat's copy moves.
fn after_merge(p: &Pull, place: Option<&Place>, by: Option<&str>) -> String {
    let lock = lock_of("home", &p.project);
    let _one = lock.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Path::new(&p.project);
    let (tip, left) = match place {
        None => (commit_of(dir, &format!("refs/heads/{}", p.onto)).unwrap_or_default(), String::new()),
        Some(place) => {
            // (a folder that is only linked to the repository, such as its notes, has no copy of the branch to bring up to date)
            match place.knows(dir, "HEAD").and_then(|ours| if ours { place.fetch(dir, &p.base).map(Some) } else { Ok(None) }) {
                Ok(Some(tip)) => {
                    if !p.fork && p.branch.starts_with(github::OWN_BRANCHES) { place.drop_branch(dir, &p.branch, &p.head, &tip); }
                    let left = catch_up(dir, &p.onto, &tip);
                    (tip, left)
                }
                Ok(None) => ("-".to_string(), String::new()),
                Err(why) => (String::new(), format!("The project here doesn't have the merge yet; Fridae tries again in a few minutes. {why}")),
            }
        }
    };
    projects::invalidate_git_state(dir);
    change(p, |x| x.tip = tip.clone());
    if !p.fork { agents::pull_merged(p, &tip, by); }
    left
}

/// A chat that was busy, or not open, when its request was merged goes on from the merge before its next turn. So does one
/// that has done nothing since: every new piece of work starts from the newest base.
pub fn settle(project: &str, tree: &chat_tree::ChatTree) {
    let dir = Path::new(project);
    let Some(p) = of_branch(project, &tree.branch).filter(|p| p.state == "merged" && p.tip.len() >= 40) else { return };
    let newest = commit_of(dir, &chat_tree::tip_of(dir, &tree.base)).filter(|n| projects::git_in(dir, &["merge-base", "--is-ancestor", &p.tip, n]).0);
    chat_tree::move_on(tree, &p.head, &newest.unwrap_or(p.tip));
}

/// The project's `base` moves forward to `tip`, with its files when it is checked out. Only ever forward, and never over
/// changes nobody has committed.
fn catch_up(dir: &Path, base: &str, tip: &str) -> String {
    let Some(was) = commit_of(dir, &format!("refs/heads/{base}")) else { return String::new() };
    if was == tip || projects::git_in(dir, &["merge-base", "--is-ancestor", tip, &was]).0 { return String::new(); }
    if !projects::git_in(dir, &["merge-base", "--is-ancestor", &was, tip]).0 {
        return format!("{base} in the project's folder has commits GitHub doesn't, so it was left as it is.");
    }
    let behind = |why: &str| format!("{base} in the project's folder is not up to date yet. {why}").trim().to_string();
    if rebasing(dir, base) { return behind("Finish the rebase there, then press Pull."); }
    match checked_out(dir, base) {
        None => { projects::git_in(dir, &["update-ref", &format!("refs/heads/{base}"), tip, &was]); String::new() }
        Some(at) => {
            let covered = chat_tree::covered(&at, "HEAD", tip);
            if !covered.is_empty() { return behind(&unkept(&covered, "press Pull")); }
            match projects::git_in(&at, &["merge", "--ff-only", "--no-autostash", "-q", tip]) {
                (true, _) => String::new(),
                (false, why) => behind(&in_the_way(&why).map(|w| w.replace("then merge.", "then press Pull.")).unwrap_or_default()),
            }
        }
    }
}

/// Closes a request without merging it. Its branch and commits stay.
pub fn close(project: &str, which: &Which) -> Result<Value, String> {
    let lock = lock_of("change", project);
    let _one = lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut v = look(project, which, true)?;
    if v["state"] != "open" { return Ok(v); }
    let (number, mut ended) = (v["number"].as_u64().unwrap_or(0), now());
    if v["repo"] != "" {
        let place = github::place_of(project).filter(|p| v["repo"] == p.repo.as_str()).ok_or("Connect GitHub first: Setup, Connections.")?;
        ended = utc_seconds(&place.close(number)?).unwrap_or(ended);
        SEEN.lock().unwrap_or_else(|e| e.into_inner()).remove(project);
    }
    let say = "Closed without merging";
    match note_for(project, &v) {
        Some(p) => { change(&p, |x| (x.state, x.step, x.say, x.ended, x.auto) = ("closed".into(), "closed".into(), say.into(), ended, false)); }
        None => BUS.put("pulls", json!({"project": project})),
    }
    for (k, x) in [("state", json!("closed")), ("step", json!("closed")), ("say", json!(say)), ("ended", json!(ended)), ("said", json!(format!("Closed #{number}. Its branch stays.")))] { v[k] = x; }
    Ok(v)
}

/// Takes back "merge when the checks pass".
pub fn wait_no_more(project: &str, which: &Which) -> Result<Value, String> {
    let mut v = look(project, which, true)?;
    if let Some(p) = note_for(project, &v) { change(&p, |p| p.auto = false); }
    v["auto"] = json!(false);
    Ok(v)
}

/// `/api/pulls`: a project's requests for the page.
pub fn api(body: &Value) -> Value {
    let project = body["project"].as_str().unwrap_or("");
    let which = || body["number"].as_u64().map(|n| Which::Number(n, body["repo"].as_str())).ok_or("Which pull request?".to_string());
    if !github::known_project(project) { return json!({"ok": false, "error": "That folder is not one of your projects."}); }
    let one = |r: Result<Value, String>| match r { Ok(v) => json!({"ok": true, "pull": v}), Err(why) => json!({"ok": false, "error": why}) };
    match body["action"].as_str().unwrap_or("list") {
        "list" => list(project, body["fresh"] == true),
        "merge" => one(which().and_then(|w| merge(project, &w, how(body), None))),
        "close" => one(which().and_then(|w| close(project, &w))),
        "wait_no_more" => one(which().and_then(|w| wait_no_more(project, &w))),
        _ => json!({"ok": false, "error": "Unknown action."}),
    }
}

pub fn how(body: &Value) -> How { How { when_ready: body["when_ready"] == true, anyway: body["anyway"] == true } }

// ----------------------------------------------------------------------------------------------------- watching

static STARTED: AtomicBool = AtomicBool::new(false);
static SOON: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

/// Look soon: a request was just opened, or waits for its checks.
pub(crate) fn wake() {
    *SOON.0.lock().unwrap_or_else(|e| e.into_inner()) = true;
    SOON.1.notify_all();
}

/// While a project has an open request on GitHub, it is asked about every few minutes (more often while checks run), so
/// chips keep up, "merge when the checks pass" happens, and one merged on GitHub is finished here.
pub(crate) fn start_watcher() {
    if STARTED.swap(true, Ordering::SeqCst) { return; }
    thread::spawn(|| {
        let mut asked: HashMap<String, Instant> = HashMap::new();
        while !agents::shutting() {
            let soon = {
                let (soon, _) = SOON.1.wait_timeout_while(SOON.0.lock().unwrap_or_else(|e| e.into_inner()), WATCH_TICK, |soon| !*soon).unwrap_or_else(|e| e.into_inner());
                std::mem::take(&mut *{ soon })
            };
            let open: Vec<Pull> = noted(|all| all.iter().filter(|p| (p.open() && !p.here()) || p.away()).cloned().collect());
            for project in open.iter().map(|p| p.project.clone()).collect::<std::collections::BTreeSet<_>>() {
                let busy = open.iter().any(|p| p.project == project && (p.auto || matches!(p.step.as_str(), "running" | "waiting" | "")));
                let wait = if busy { WATCH_SOON } else { WATCH_LATER };
                if !soon && asked.get(&project).is_some_and(|at| at.elapsed() < wait) { continue; }
                asked.insert(project.clone(), Instant::now());
                watch(&project);
            }
        }
    });
}

/// One look at a project's open requests, and the merges that waited for it.
fn watch(project: &str) {
    let Some(place) = github::place_of(project) else { return };
    for p in noted(|all| all.iter().filter(|p| p.away() && p.repo == place.repo && same(&p.project, project)).cloned().collect::<Vec<_>>()) {
        after_merge(&p, Some(&place), None);
    }
    let Ok(seen) = ask(project, &place, true) else { return };
    for v in seen.pulls.iter().filter(|v| v["auto"] == true && v["state"] == "open") {
        let number = v["number"].as_u64().unwrap_or(0);
        match v["step"].as_str() {
            // refused although its checks passed (a merge queue, a rule of the repository): said once, and left to the user
            Some("ready") => if let Err(why) = merge_of(project, &Which::Number(number, Some(&place.repo)), How::default(), None, note_for(project, v).map(|p| p.only).filter(|o| !o.is_empty()).as_deref())
                && let Some(p) = note_for(project, v) { change(&p, |p| (p.auto, p.held) = (false, why)); },
            Some("running" | "waiting") => {}
            // it needs someone first: a failed check, a conflict, a review
            _ => if let Some(p) = note_for(project, v) { change(&p, |p| p.auto = false); },
        }
    }
}

#[cfg(test)]
mod tests;
