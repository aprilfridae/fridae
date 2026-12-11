//! Swarm: a Lead's experts working in parallel, each writer in its own git worktree, talking on one board.
//! Spec: docs/superpowers/specs/2026-11-24-swarm-design.md.
//!
//!   WORK/swarm/<run>/board.jsonl          app-written board log (`request`)
//!   WORK/swarm/members.json               member directory for `rbxteam.py` (`paths::app_protected`)
//!   WORK/swarm-trees/<run>/<name>         writer worktree on `fridae/swarm-<run>-<name>`
//!   WORK/swarm-trees/<run>/_integration   integration worktree on `fridae/swarm-<run>`

use crate::{
    agents::{self, Agent},
    paths::{self, Start},
    projects,
};
#[cfg_attr(test, allow(unused_imports))]
use crate::agents::Ask;
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

static WATCH_WAKE: LazyLock<(Mutex<bool>, Condvar)> = LazyLock::new(|| (Mutex::new(false), Condvar::new()));

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }
fn wake_watch() { *lock(&WATCH_WAKE.0) = true; WATCH_WAKE.1.notify_one(); }

/// Setting: most experts working at once (1..=MAX_CEILING).
pub const MAX_CEILING: usize = 8;
pub const CEILING_KEY: &str = "swarm_ceiling";
pub const DEFAULT_CEILING: usize = 4;
/// Seconds without output before a working member is nudged, and again before it is stopped.
pub const SILENT: f64 = 600.0;
const PAGE_LINES: usize = 200;
const TEXT_MAX: usize = 4000;
const AGENT_KINDS: [&str; 3] = ["msg", "done", "verify"];
const RESERVED: [&str; 6] = ["lead", "all", "user", "you", "librarian", "system"];
pub const NO_RUN: &str = "No swarm is running for this chat.";

#[cfg(test)]
thread_local! {
    static TEST_CEILING: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

fn clamp_ceiling(v: Option<i64>) -> usize {
    v.map(|n| n.clamp(1, MAX_CEILING as i64) as usize).unwrap_or(DEFAULT_CEILING)
}

/// The user's ceiling on members working at once (default 4, at most MAX_CEILING).
pub fn ceiling() -> usize {
    #[cfg(test)]
    if let Some(n) = TEST_CEILING.with(|c| c.get()) { return n; }
    paths::setting_with(CEILING_KEY, |v| clamp_ceiling(v.and_then(serde_json::Value::as_i64)))
}

pub fn ceiling_in(cfg: &serde_json::Map<String, serde_json::Value>) -> usize {
    #[cfg(test)]
    if let Some(n) = TEST_CEILING.with(|c| c.get()) { return n; }
    clamp_ceiling(cfg.get(CEILING_KEY).and_then(serde_json::Value::as_i64))
}

/// Save the ceiling (clamped) and return it.
pub fn set_ceiling(v: i64) -> usize {
    let n = clamp_ceiling(Some(v));
    paths::update_config(|cfg| cfg.insert(CEILING_KEY.into(), json!(n)));
    n
}

#[derive(Clone, Debug, Default)]
struct Member {
    id: String,
    name: String,
    role: String,
    state: &'static str,
    ai: String,
    model: Option<String>,
    writer: bool,
    branch: Option<String>,
    tree: Option<PathBuf>,
    brief: String,
    pending: Vec<(f64, String)>,
    nudged: Option<f64>,
    verifies: Option<String>,
    verdict: Option<(bool, String)>,
    verify_wanted: bool,
    answering: usize,
    leftover: Option<PathBuf>,
    woken_at: Option<f64>,
}

impl Member {
    fn new(name: &str, role: &str) -> Member {
        Member { name: name.into(), role: role.into(), state: "active", ..Default::default() }
    }
}

struct Run {
    id: String,
    lead: String,
    project: String,
    base: String,
    integration: String,
    int_tree: PathBuf,
    members: Vec<Member>,
    posts: usize,
    woke_at: usize,
    lead_woke: f64,
    reviews: u32,
}

static RUNS: Mutex<Vec<Run>> = Mutex::new(Vec::new());
fn runs() -> MutexGuard<'static, Vec<Run>> { lock(&RUNS) }
fn root() -> PathBuf { paths::work("swarm") }
fn trees() -> PathBuf { paths::work("swarm-trees") }
pub fn board_file(run: &str) -> PathBuf { root().join(run).join("board.jsonl") }
fn index_file() -> PathBuf { root().join("members.json") }

// ------------------------------------------------------------------ git

fn git(dir: &Path, args: &[&str]) -> (bool, String) {
    let mut cmd = Command::new("git");
    cmd.args(projects::GIT_SAFE).args(args).current_dir(dir).env("GIT_TERMINAL_PROMPT", "0");
    paths::quiet(&mut cmd);
    match cmd.run_output() {
        Ok(o) => {
            let mut text = String::from_utf8_lossy(&o.stdout).trim_end().to_string();
            let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
            if !err.is_empty() {
                text = if text.is_empty() { err } else { format!("{text}\n{err}") };
            }
            (o.status.success(), text)
        }
        Err(e) => (false, format!("Could not run git: {e}")),
    }
}

/// git with a neutral identity when the project has none (`-c` only lasts this call).
fn git_id(dir: &Path, args: &[&str]) -> (bool, String) {
    let mut all = Vec::new();
    if !git(dir, &["config", "user.name"]).0 {
        all.extend(["-c", "user.name=Fridae", "-c", "user.email=fridae-studios@localhost"]);
    }
    all.extend(args);
    git(dir, &all)
}

/// Commit everything in a member's copy (excluding `.fridae`), finishing any merge under way.
fn commit_tree(tree: &Path, message: &str) -> bool {
    if !tree.is_dir() { return false; }
    let _ = git(tree, &["add", "-A", "--", ".", ":(exclude).fridae"]);
    let staged = !git(tree, &["diff", "--cached", "--quiet"]).0;
    let merging = git(tree, &["rev-parse", "-q", "--verify", "MERGE_HEAD"]).0;
    (staged || merging) && git_id(tree, &["commit", "--no-verify", "-q", "-m", message]).0
}

fn remove_tree(project: &str, tree: &Path) {
    let p = Path::new(project);
    let _ = git(p, &["worktree", "remove", "--force", &tree.display().to_string()]);
    let _ = fs::remove_dir_all(tree);
    let _ = git(p, &["worktree", "prune"]);
}

fn cleanup_member_tree(project: &str, tree: &Path, merged: bool, branch: Option<&str>) {
    remove_tree(project, tree);
    if merged && let Some(b) = branch { let _ = git(Path::new(project), &["branch", "-D", b]); }
}

fn conflict_files(dir: &Path) -> String { git(dir, &["diff", "--name-only", "--diff-filter=U"]).1 }
fn format_files(raw: &str) -> String { raw.lines().collect::<Vec<_>>().join(", ") }
fn team_uid(prefix: char) -> String { format!("{prefix}{}{}", (paths::now_secs() * 1000.0) as u64, &paths::random_hex(1)[..4]) }
fn str_list(v: &Value) -> Vec<String> { v.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect() }

/// Active swarm project roots, integration worktrees, and live member worktrees for restore-isolation checks.
pub fn active_worktrees() -> Vec<PathBuf> {
    runs().iter().flat_map(|r| {
        [PathBuf::from(&r.project), r.int_tree.clone()].into_iter()
            .chain(r.members.iter().flat_map(|m| m.tree.iter().cloned().chain(m.leftover.iter().cloned())))
    }).collect()
}

/// Reconcile orphaned clean swarm worktree checkouts left behind by an unexpected exit.
pub fn reconcile_on_startup() { reconcile_dir(&trees()); }

fn is_active_run_dir(run_dir: &Path) -> bool {
    run_dir.file_name().and_then(|n| n.to_str()).is_some_and(|name| runs().iter().any(|r| r.id == name))
}

fn is_active_tree(tree: &Path) -> bool {
    let canon = fs::canonicalize(tree).ok();
    let eq = |p: &Path| p == tree || canon.as_ref().is_some_and(|c| fs::canonicalize(p).ok().as_ref() == Some(c));
    runs().iter().any(|r| eq(&r.int_tree) || r.members.iter().any(|m| m.tree.as_deref().is_some_and(eq) || m.leftover.as_deref().is_some_and(eq)))
}

fn reconcile_dir(root: &Path) {
    let Ok(entries) = fs::read_dir(root) else { return };
    let mut repos = std::collections::HashSet::new();
    for entry in entries.flatten() {
        let run_dir = entry.path();
        if !run_dir.is_dir() || is_active_run_dir(&run_dir) { continue; }
        let Ok(children) = fs::read_dir(&run_dir) else { continue };
        for child in children.flatten() {
            let tree = child.path();
            if !tree.is_dir() || !tree.join(".git").exists() || is_active_tree(&tree) { continue; }
            let (ok_c, common) = git(&tree, &["rev-parse", "--path-format=absolute", "--git-common-dir"]);
            let Some(repo) = ok_c.then(|| PathBuf::from(common.trim())).and_then(|p| p.parent().map(Path::to_path_buf)).filter(|r| r.is_dir()) else { continue };
            let (ok_s, status) = git(&tree, &["status", "--porcelain"]);
            if ok_s && status.trim().is_empty() && !is_active_tree(&tree) && !is_active_run_dir(&run_dir) {
                let _ = git(&repo, &["worktree", "remove", "--force", &tree.display().to_string()]);
                if tree.exists() { let _ = fs::remove_dir_all(&tree); }
            }
            repos.insert(repo);
        }
        if !is_active_run_dir(&run_dir) && fs::read_dir(&run_dir).ok().is_some_and(|mut it| it.next().is_none()) {
            let _ = fs::remove_dir(&run_dir);
        }
    }
    for repo in repos { let _ = git(&repo, &["worktree", "prune"]); }
}

/// Commits on `branch` that `onto` does not have.
fn ahead(dir: &Path, onto: &str, branch: &str) -> usize {
    git(dir, &["rev-list", "--count", &format!("{onto}..{branch}")]).1.trim().parse().unwrap_or(0)
}

fn new_run(lead: &str, project: &str) -> Result<Run, String> {
    let dir = Path::new(project);
    if !dir.join(".git").exists() && !git(dir, &["init", "-q"]).0 {
        return Err("Could not make the project a git repository.".into());
    }
    let dirty = !git(dir, &["status", "--porcelain"]).1.trim().is_empty();
    let has_head = git(dir, &["rev-parse", "-q", "--verify", "HEAD"]).0;
    if (dirty || !has_head) && projects::checkpoint(project, "Before the swarm (Fridae checkpoint)").is_none() {
        return Err("Could not save the project's files before the swarm.".into());
    }
    let (ok, base) = git(dir, &["rev-parse", "HEAD"]);
    if !ok { return Err("The project has no commit to start from.".into()); }
    let id = paths::random_hex(1)[..8].to_string();
    let integration = format!("fridae/swarm-{id}");
    if !git(dir, &["branch", &integration, base.trim()]).0 {
        return Err("Could not make the swarm's integration branch.".into());
    }
    let int_tree = trees().join(&id).join("_integration");
    let _ = fs::create_dir_all(int_tree.parent().unwrap());
    let (ok, why) = git(dir, &["worktree", "add", "-q", &int_tree.display().to_string(), &integration]);
    if !ok { return Err(format!("Could not make the swarm's integration copy: {why}")); }
    let (ai, model) = librarian_model();
    let librarian = Member {
        ai, model, brief: "Answers knowledge questions from the vault and files what the swarm learns.".into(),
        ..Member::new("librarian", "librarian")
    };
    let _ = fs::create_dir_all(root().join(&id));
    Ok(Run {
        id, lead: lead.into(), project: project.into(), base: base.trim().into(),
        integration, int_tree, members: vec![librarian], posts: 0, woke_at: 0, lead_woke: 0.0, reviews: 0,
    })
}

// ------------------------------------------------------------------ names and models

/// "Shop UI!" -> "shop-ui": lowercase letters, digits and single dashes, 24 characters at most.
pub fn handle(hint: &str) -> String {
    let mut out = String::new();
    for c in hint.trim().trim_start_matches('@').chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() { out.push(c); }
        else if !out.is_empty() && !out.ends_with('-') { out.push('-'); }
    }
    let out: String = out.trim_matches('-').chars().take(24).collect();
    let out = out.trim_end_matches('-');
    if out.is_empty() { "member".into() } else { out.into() }
}

fn unique_name(run: &Run, hint: &str) -> String {
    let base = handle(hint);
    let taken = |n: &str| RESERVED.contains(&n) || run.members.iter().any(|m| m.name == n);
    if !taken(&base) { base } else { (2..).map(|i| format!("{base}-{i}")).find(|n| !taken(n)).unwrap() }
}

/// DeepSeek and GLM only do simple work (the Librarian), never checking or leading.
pub fn cheap(model: Option<&str>) -> bool {
    model.is_some_and(|m| { let m = m.to_lowercase(); m.contains("deepseek") || m.contains("glm") })
}

fn librarian_model() -> (String, Option<String>) {
    let offered: Vec<_> = crate::opencode::models().into_iter().map(|(id, _)| id).collect();
    let pick = crate::opencode::WRITERS.iter().find(|w| offered.iter().any(|o| o == *w)).unwrap_or(&crate::opencode::WRITERS[2]);
    ("opencode".into(), Some(pick.to_string()))
}

/// Where a verifier runs: the Lead's AI and model, unless cheap (then Claude's default).
pub fn verifier_model(lead_ai: &str, lead_model: Option<&str>, default_model: Option<&str>) -> (String, Option<String>) {
    if cheap(lead_model.or(default_model)) { ("claude".into(), None) }
    else { (lead_ai.into(), lead_model.map(str::to_string)) }
}

// ------------------------------------------------------------ a strong Lead

/// Guarded setting "Keep the Lead on a strong model" (`paths::strong_lead_on`).
pub const STRONG_LEAD_KEY: &str = "strong_lead";
const LIGHT: [&str; 7] = ["flash", "haiku", "mini", "nano", "lite", "small", "free"];
const STRONG: [&str; 8] = ["claude-opus", "gpt", "gemini", "kimi", "qwen", "grok", "minimax", "claude-sonnet"];

fn lead_rank(id: &str) -> Option<(usize, bool, std::cmp::Reverse<(u32, u32)>)> {
    if cheap(Some(id)) { return None; }
    let name = id.rsplit_once('/').map_or(id, |(_, m)| m).to_lowercase();
    let parts = || name.split(['-', '_', '.']);
    if parts().any(|p| LIGHT.contains(&p)) { return None; }
    let family = STRONG.iter().position(|f| name.starts_with(f)).unwrap_or(STRONG.len());
    let big = parts().any(|p| matches!(p, "pro" | "max"));
    let version: String = name.chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let mut v = version.split('.').map(|n| n.parse::<u32>().unwrap_or(0));
    Some((family, !big, std::cmp::Reverse((v.next().unwrap_or(0), v.next().unwrap_or(0)))))
}

/// The strongest of `ids` for a Lead (`lead_rank`), or None when all are cheap/light.
pub fn strongest(ids: &[String]) -> Option<String> {
    ids.iter().filter_map(|id| lead_rank(id).map(|r| (r, id))).min_by_key(|(r, _)| *r).map(|(_, id)| id.clone())
}

/// Environment inputs for `lead_model`.
pub struct LeadWorld<'a> {
    pub strong_of: &'a dyn Fn(&str) -> Option<String>,
    pub installed: &'a dyn Fn(&str) -> bool,
    pub gemini_default: Option<String>,
}

/// Replacement AI/model for a Lead turn when its configured model is cheap, or None.
pub fn lead_model(leads: bool, on: bool, ai: &str, model: Option<&str>, world: &LeadWorld) -> Option<(String, Option<String>)> {
    if !leads || !on || !cheap(model) { return None; }
    if let Some(m) = (world.strong_of)(ai).filter(|m| !cheap(Some(m))) { return Some((ai.into(), Some(m))); }
    if ai != "claude" && (world.installed)("claude") { return Some(("claude".into(), Some("opus".into()))); }
    if ai != "gemini" && (world.installed)("gemini") && !cheap(world.gemini_default.as_deref()) {
        return Some(("gemini".into(), world.gemini_default.clone()));
    }
    None
}

/// Real host world for `lead_model`.
pub fn lead_world() -> LeadWorld<'static> {
    LeadWorld {
        strong_of: &|ai| match ai {
            "opencode" => crate::opencode::strong_model(),
            "claude" => Some("opus".into()),
            _ => crate::expert_ai::default_of(ai).filter(|m| !cheap(Some(m))).or_else(|| strongest(&crate::expert_ai::models_of(ai))),
        },
        installed: &|ai| paths::find_ai(ai).is_some(),
        gemini_default: crate::expert_ai::default_of("gemini"),
    }
}

/// "DeepSeek" or "GLM": display name for the cheap model a Lead was moved off.
pub fn cheap_name(model: &str) -> &'static str {
    if model.to_lowercase().contains("deepseek") { "DeepSeek" } else { "GLM" }
}

/// Whether this chat leads a swarm.
pub fn leads(agent_id: &str) -> bool { !agent_id.is_empty() && runs().iter().any(|r| r.lead == agent_id) }

/// The checks a verifier runs, based on project files present in `tree`.
pub fn checks_for(tree: &Path) -> Vec<String> {
    let has = |f: &str| tree.join(f).exists();
    let any_ext = |ext: &str| fs::read_dir(tree).into_iter().flatten().flatten().any(|e| e.file_name().to_string_lossy().ends_with(ext));
    [
        (has("default.project.json") || any_ext(".project.json"), "rojo build -o /tmp/check.rbxl (the Rojo project builds)"),
        (has("selene.toml"), "selene . (Luau lint)"),
        (has(".luaurc") || has("default.project.json"), "luau-lsp analyze or luau-analyze on the changed .luau/.lua files (Luau type check)"),
        (has("Cargo.toml"), "cargo test"),
        (has("package.json"), "npm test (and npm run build when the package has one)"),
        (has("pyproject.toml") || has("setup.py") || tree.join("tests").is_dir(), "python -m unittest discover tests (or pytest)"),
        (has("Makefile"), "make test, when the Makefile has it"),
    ].into_iter().filter_map(|(ok, cmd)| ok.then(|| cmd.into())).collect()
}

// ------------------------------------------------------------------ the board

/// Recipients as stored: "@name", "@role" or "@all", lowercase, plus @mentions in `text`.
pub fn recipients(to: &[String], text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for t in to.iter().map(String::as_str).chain(text.split_whitespace().filter(|w| w.starts_with('@'))) {
        let h = t.trim().trim_start_matches('@').trim_end_matches(|c: char| !c.is_ascii_alphanumeric()).to_lowercase();
        if !h.is_empty() && h.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            let tag = format!("@{h}");
            if !out.contains(&tag) { out.push(tag); }
        }
    }
    out
}

/// Whether a post is addressed to this member (by name, role, or `@all`).
pub fn mentions(to: &[String], name: &str, role: &str) -> bool {
    to.iter().any(|t| { let t = t.trim_start_matches('@'); t == "all" || t == name || (!role.is_empty() && t == role) })
}

fn append_line(run: &str, post: &Value) -> bool {
    let file = board_file(run);
    let _ = fs::create_dir_all(file.parent().unwrap());
    fs::OpenOptions::new().create(true).append(true).open(&file).and_then(|mut f| writeln!(f, "{post}")).is_ok()
}

/// Every post on a run's board, oldest first.
pub fn read_board(run: &str) -> Vec<Value> {
    fs::read_to_string(board_file(run)).unwrap_or_default().lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter(Value::is_object).collect()
}

fn post_in(run: &mut Run, from: &str, to: &[String], kind: &str, text: &str) -> Value {
    let to = recipients(to, if from == "system" { "" } else { text });
    let text: String = text.trim().chars().take(TEXT_MAX).collect();
    let t = paths::now_secs();
    let post = json!({"t": t, "from": from, "to": to, "kind": kind, "text": text});
    append_line(&run.id, &post);
    run.posts += 1;
    agents::BUS.put("swarm", json!({"lead": run.lead}));
    let line = format!("@{from} ({kind}): {text}");
    let mut ask_librarian = false;
    for m in &mut run.members {
        if m.name == from || !mentions(&to, &m.name, &m.role) || m.state == "stopped" || (from == "system" && m.state == "merged") {
            continue;
        }
        let direct = to.iter().any(|t| { let t = t.trim_start_matches('@'); t == m.name || t == m.role });
        if !direct && matches!(m.role.as_str(), "librarian" | "verifier") { continue; }
        if m.role == "librarian" && from != "system" && !librarian::is_remember(&text) {
            m.answering += 1;
            ask_librarian = true;
            continue;
        }
        m.pending.push((t, line.clone()));
    }
    if ask_librarian { librarian_asked(run, from, &text); }
    post
}

fn wake_idle_lead(run: &mut Run) {
    let Some(lead) = agents::get(&run.lead).filter(|l| !l.busy() && l.queued() == 0) else { return };
    let since = live::seen(&run.id, &run.lead).max(run.lead_woke);
    let new: Vec<Value> = read_board(&run.id).into_iter()
        .filter(|p| p["t"].as_f64().unwrap_or(0.0) > since && !matches!(p["from"].as_str(), Some("lead" | "system")))
        .filter(|p| p["to"].as_array().is_some_and(|to| to.iter().any(|t| t == "@lead")))
        .collect();
    let Some(last) = new.iter().filter_map(|p| p["t"].as_f64()).reduce(f64::max) else { return };
    run.lead_woke = last;
    let mut who = Vec::new();
    for p in &new {
        let f = format!("@{}", p["from"].as_str().unwrap_or("?"));
        if !who.contains(&f) { who.push(f); }
    }
    let n = new.len();
    wake_lead(&lead, &format!(
        "{n} new post{} for you on your swarm's board (from {}). Read them with rbx_team action 'board', act on what needs you, give the user a short update if it matters to them, then end your turn.",
        if n == 1 { "" } else { "s" }, who.join(", ")
    ));
}

// ------------------------------------------------------------------ acting on agents (recorded in tests)

#[cfg(test)]
pub static SENT: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// Tests: what was sent to this chat, oldest first.
#[cfg(test)]
pub fn sent_to(id: &str) -> Vec<String> {
    SENT.lock().unwrap().iter().filter(|(a, _)| a == id).map(|(_, t)| t.clone()).collect()
}

fn deliver(agent: &Arc<Agent>, text: &str, first: bool) {
    #[cfg(test)] { let _ = first; SENT.lock().unwrap().push((agent.id.clone(), text.into())); }
    #[cfg(not(test))] {
        let (a, t) = (agent.clone(), text.to_string());
        thread::spawn(move || if first { a.send(&t, &Ask::default()) } else { a.ask(&t, &Ask { app: true, ..Default::default() }) });
    }
}

fn wake_lead(lead: &Arc<Agent>, text: &str) {
    #[cfg(test)] SENT.lock().unwrap().push((lead.id.clone(), text.into()));
    #[cfg(not(test))]
    if lead.studio_lead() { lead.wake_studio(text); }
    else { let (a, t) = (lead.clone(), text.to_string()); thread::spawn(move || a.ask(&t, &Ask { app: true, ..Default::default() })); }
}

fn stop_agent(agent: &Arc<Agent>) {
    crate::team::release(agent);
    #[cfg(test)] SENT.lock().unwrap().push((agent.id.clone(), "<stopped>".into()));
    #[cfg(not(test))] agent.stop();
}

const STARTING_FOR: f64 = 30.0;
fn busy(m: &Member) -> bool { !m.id.is_empty() && agents::get(&m.id).is_some_and(|a| a.busy()) }
fn holds(m: &Member) -> bool { !m.id.is_empty() && agents::get(&m.id).is_some_and(|a| a.holds_slot()) }
fn starting(m: &Member) -> bool { m.woken_at.is_some_and(|t| paths::now_secs() - t < STARTING_FOR) && !holds(m) }
fn at_work(run: &Run) -> usize { run.members.iter().filter(|m| m.role != "librarian" && (holds(m) || starting(m))).count() }

fn shown_status(m: &Member) -> &'static str {
    match m.state {
        "stopped" => "stopped",
        "verifying" => "verifying",
        _ if busy(m) || m.answering > 0 => "working",
        "merged" => "merged",
        "failed" => "failed",
        _ => "parked",
    }
}

// ------------------------------------------------------------------ joining

/// Reserved slot for a new member before its chat starts.
pub struct Prepared {
    pub run: String,
    pub name: String,
    pub tree: Option<PathBuf>,
}

impl Prepared {
    /// The folder the member works in, or None to share the Lead's folder.
    pub fn folder(&self) -> Option<String> { self.tree.as_ref().map(|t| t.display().to_string()) }
}

/// Reserve a member slot on `lead`'s run (creating the run on first member) and optional writer worktree.
pub fn prepare(lead: &Agent, hint: &str, writer: bool) -> Option<Prepared> {
    let project = lead.project().filter(|p| Path::new(p).is_dir())?;
    if !projects::git_installed() || is_member(&lead.id) { return None; }
    let (run_id, run_project, integration, name, tree, branch) = {
        let mut all = runs();
        let at = match all.iter().position(|r| r.lead == lead.id && projects::same(&r.project, &project)) {
            Some(i) => i,
            None => { all.push(new_run(&lead.id, &project).ok()?); all.len() - 1 }
        };
        let run = &mut all[at];
        let name = unique_name(run, hint);
        let mut m = Member::new(&name, "worker");
        if !writer {
            run.members.push(m);
            return Some(Prepared { run: run.id.clone(), name, tree: None });
        }
        let branch = format!("{}-{name}", run.integration);
        let tree = trees().join(&run.id).join(&name);
        (m.writer, m.branch, m.tree) = (true, Some(branch.clone()), Some(tree.clone()));
        run.members.push(m);
        (run.id.clone(), run.project.clone(), run.integration.clone(), name, tree, branch)
    };
    if !git(Path::new(&run_project), &["worktree", "add", "-q", "-b", &branch, &tree.display().to_string(), &integration]).0 {
        if let Some(run) = runs().iter_mut().find(|r| r.id == run_id) { run.members.retain(|m| m.name != name); }
        return None;
    }
    Some(Prepared { run: run_id, name, tree: Some(tree) })
}

/// Register a newly started member chat in the run.
pub fn joined(p: &Prepared, agent: &Agent, role: &str, brief: &str) {
    let mut all = runs();
    let Some(run) = all.iter_mut().find(|r| r.id == p.run) else { return };
    if let Some(m) = run.members.iter_mut().find(|m| m.name == p.name) {
        (m.id, m.role, m.ai, m.model, m.brief) = (agent.id.clone(), role.into(), agent.ai(), agent.model(), brief.chars().take(4000).collect());
    }
    let what = if p.tree.is_some() { "in its own copy" } else { "reading only" };
    post_in(run, "system", &[], "system", &format!("@{} joined as {role}, {what}.", p.name));
    write_index(&all);
    drop(all);
    wake_watch();
}

/// Discard a prepared member slot whose chat failed to start.
pub fn discard(p: Prepared) {
    let mut all = runs();
    let Some(run) = all.iter_mut().find(|r| r.id == p.run) else { return };
    if let Some(i) = run.members.iter().position(|m| m.name == p.name && m.id.is_empty()) {
        let m = run.members.remove(i);
        if let (Some(t), Some(b)) = (&m.tree, &m.branch) { cleanup_member_tree(&run.project, t, true, Some(b)); }
    }
}

fn any_member(agent_id: &str, pred: impl Fn(&Member) -> bool) -> bool {
    !agent_id.is_empty() && runs().iter().any(|r| r.members.iter().any(|m| m.id == agent_id && pred(m)))
}

/// Whether this chat is a member of a run (not its Lead).
pub fn is_member(agent_id: &str) -> bool { any_member(agent_id, |_| true) }
/// Whether this chat is an active (not merged/stopped) swarm member.
pub fn is_active_member(agent_id: &str) -> bool { any_member(agent_id, |m| !matches!(m.state, "merged" | "stopped")) }
/// Whether this chat is a run's Librarian.
pub fn is_librarian(agent_id: &str) -> bool { any_member(agent_id, |m| m.role == "librarian") }

/// The real project of a member or Lead, or None.
pub fn project_of(agent_id: &str) -> Option<String> {
    runs().iter().find(|r| r.lead == agent_id || r.members.iter().any(|m| m.id == agent_id)).map(|r| r.project.clone())
}

fn write_index(all: &[Run]) {
    let mut map = serde_json::Map::new();
    for r in all {
        let board = board_file(&r.id).display().to_string();
        let entry = |name: &str, role: &str, is_lead: bool| json!({"run": r.id, "name": name, "role": role, "lead": r.lead, "board": board, "is_lead": is_lead});
        map.insert(r.lead.clone(), entry("lead", "lead", true));
        for m in r.members.iter().filter(|m| !m.id.is_empty()) {
            map.insert(m.id.clone(), entry(&m.name, &m.role, false));
        }
    }
    let file = index_file();
    let _ = fs::create_dir_all(file.parent().unwrap());
    let _ = crate::promo::write_atomic(&file, Value::Object(map).to_string().as_bytes());
}

// ------------------------------------------------------------------ requests from members (`rbx_team`)

/// Handle `rbx_team` action "post" through the app.
pub fn request(req: &Value) -> Value {
    let kind = req["kind"].as_str().filter(|k| !k.is_empty()).unwrap_or("msg");
    match post_from(req["from"].as_str().unwrap_or(""), &str_list(&req["to"]), kind, req["text"].as_str().unwrap_or("").trim()) {
        Ok(t) => json!({"status": "done", "text": t}),
        Err(e) => json!({"status": "refused", "reason": e}),
    }
}

/// Post by a member or Lead (by chat id), handling `done` verification and `verify` verdicts.
pub fn post_from(agent_id: &str, to: &[String], kind: &str, text: &str) -> Result<String, String> {
    if !AGENT_KINDS.contains(&kind) { return Err(format!("A post's kind is msg, done or verify, not \"{kind}\".")); }
    if text.is_empty() { return Err("Give the post's text.".into()); }
    let mut all = runs();
    let Some(run) = all.iter_mut().find(|r| r.lead == agent_id || r.members.iter().any(|m| m.id == agent_id)) else {
        return Err("You are not part of a swarm, so there is no board to post on.".into());
    };
    let at = run.members.iter().position(|m| m.id == agent_id);
    let from = at.map(|i| run.members[i].name.clone()).unwrap_or_else(|| "lead".into());
    post_in(run, &from, to, kind, text);
    let said = match (at, kind) {
        (Some(i), "done") => on_done(run, i, text),
        (Some(i), "verify") if run.members[i].verifies.is_some() => {
            run.members[i].verdict = Some((verdict_of(text).unwrap_or(false), text.into()));
            "Verdict recorded. End your turn now.".into()
        }
        _ => "Posted.".into(),
    };
    pump(run);
    wake_idle_lead(run);
    write_index(&all);
    Ok(said)
}

/// User posts from the page (as "you").
pub fn post_as_user(lead: &str, to: &[String], text: &str) -> Result<(), String> {
    if text.trim().is_empty() { return Err("Write something to post.".into()); }
    let mut all = runs();
    let Some(run) = all.iter_mut().find(|r| r.lead == lead) else { return Err(NO_RUN.into()) };
    let to = if to.is_empty() { vec!["@lead".into()] } else { to.to_vec() };
    post_in(run, "you", &to, "msg", text);
    pump(run);
    wake_idle_lead(run);
    Ok(())
}

/// PASS or FAIL as a verdict's first word (ignoring markdown/punctuation).
pub fn verdict_of(text: &str) -> Option<bool> {
    match text.split_whitespace().next()?.trim_matches(|c: char| !c.is_ascii_alphabetic()).to_uppercase().as_str() {
        "PASS" | "PASSED" => Some(true),
        "FAIL" | "FAILED" => Some(false),
        _ => None,
    }
}

fn on_done(run: &mut Run, i: usize, text: &str) -> String {
    let m = &run.members[i];
    let (Some(tree), Some(branch)) = (m.tree.clone(), m.branch.clone()) else { return "Noted. End your turn now.".into() };
    if matches!(m.state, "merged" | "stopped") { return "Your part was already merged. End your turn now.".into(); }
    let first: String = text.lines().next().unwrap_or("").chars().take(72).collect();
    commit_tree(&tree, &format!("@{}: {first}", m.name));
    if ahead(Path::new(&run.project), &run.integration, &branch) == 0 {
        let name = m.name.clone();
        finish_member(run, i, "merged");
        post_in(run, "system", &[format!("@{name}"), "@lead".into()], "merged", &format!("@{name} changed no files, so there was nothing to merge."));
        return "Your copy had no changes, so nothing was merged. End your turn now.".into();
    }
    (run.members[i].state, run.members[i].verify_wanted) = ("verifying", true);
    "Your work was saved on your branch and a verifier will check it. End your turn now: you are woken if it fails.".into()
}

// ------------------------------------------------------------------ verification and merging

fn verifier_brief(run: &Run, m: &Member, tree: &Path) -> String {
    let checks = checks_for(tree);
    let checks = if checks.is_empty() { "No checks were found: read the diff closely and run whatever the project defines.".into() } else { format!("Run these where present:\n- {}", checks.join("\n- ")) };
    let stat = git(tree, &["diff", "--stat", &format!("{}...HEAD", run.integration)]).1;
    format!(
        "Verify @{name}'s work before it is merged. Its branch {branch} is checked out in your folder ({folder}).\n\n\
         Its brief was:\n{brief}\n\nWhat changed (git diff --stat {int}...HEAD):\n{stat}\n\n{checks}\n\n\
         Read the full diff (git diff {int}...HEAD) adversarially against the brief: anything missing, broken, insecure or \
         outside the brief is a FAIL. Change no files. Finish with rbx_team action 'post' kind 'verify', text starting PASS or \
         FAIL followed by what you checked and, for FAIL, exactly what failed and where. Then end your turn; your reply's first \
         word is PASS or FAIL too.",
        name = m.name, branch = m.branch.as_deref().unwrap_or(""), folder = tree.display(),
        brief = if m.brief.is_empty() { "(no brief recorded)" } else { &m.brief }, int = run.integration,
    )
}

fn start_verifier(run: &mut Run, i: usize) -> bool {
    let target = run.members[i].clone();
    let Some(tree) = target.tree.clone() else { return false };
    let brief = verifier_brief(run, &target, &tree);
    if let Some(v) = run.members.iter_mut().find(|v| v.verifies.as_deref() == Some(&target.name) && v.state != "stopped")
        && let Some(agent) = agents::get(&v.id).filter(|a| !a.busy())
    {
        (v.verdict, v.state, v.woken_at) = (None, "active", Some(paths::now_secs()));
        deliver(&agent, &format!("@{} says it fixed what failed. Check again.\n\n{brief}", target.name), false);
        return true;
    }
    let Some(lead) = agents::get(&run.lead) else { return false };
    let (ai, model) = verifier_model(&lead.ai(), lead.model().as_deref(), crate::expert_ai::default_of(&lead.ai()).as_deref());
    let name = unique_name(run, &format!("verify-{}", target.name));
    let Some(agent) = agents::spawn_on(&team_uid('v'), "critic", &format!("Verify: {}", target.name), Some(tree.display().to_string()), ai, model, Some(&run.lead), None) else { return false };
    run.members.push(Member {
        id: agent.id.clone(), ai: agent.ai(), model: agent.model(), verifies: Some(target.name.clone()),
        woken_at: Some(paths::now_secs()), brief: format!("Checks @{}'s branch before it is merged.", target.name),
        ..Member::new(&name, "verifier")
    });
    post_in(run, "system", &[], "system", &format!("@{name} is checking @{}'s work.", target.name));
    deliver(&agent, &brief, true);
    true
}

fn on_verdict(run: &mut Run, vi: usize, reply: &str, stopped: bool) {
    let v = run.members[vi].clone();
    let Some(target) = v.verifies.clone() else { return };
    let Some(ti) = run.members.iter().position(|m| m.name == target) else { return };
    if run.members[ti].state != "verifying" { return; }
    let (pass, why) = match (&v.verdict, verdict_of(reply)) {
        (Some((p, t)), _) => (*p, t.clone()),
        (None, Some(p)) => (p, reply.trim().chars().take(TEXT_MAX).collect()),
        (None, None) if stopped => (false, "The verifier was stopped before it gave a verdict.".into()),
        (None, None) => (false, "The verifier ended without a PASS or FAIL verdict.".into()),
    };
    if v.verdict.is_none() {
        post_in(run, &v.name, &[format!("@{target}")], "verify", &format!("{} {why}", if pass { "PASS" } else { "FAIL" }));
    }
    run.members[vi].state = if pass { "merged" } else { "failed" };
    if !pass {
        run.members[ti].state = "failed";
        let failed_why = why.trim_start_matches(|c: char| c.is_ascii_alphabetic() || matches!(c, '*' | ':' | ' '));
        post_in(run, "system", &[format!("@{target}")], "failed", &format!("@{target} your work failed verification: {failed_why}\nFix it in your copy, then post done again."));
        return;
    }
    merge(run, ti);
}

fn merge(run: &mut Run, i: usize) {
    let m = run.members[i].clone();
    let (Some(branch), Some(tree)) = (m.branch.clone(), m.tree.clone()) else { return };
    if git_id(&run.int_tree, &["merge", "--no-ff", "-q", "-m", &format!("Swarm: merge @{} (verified)", m.name), &branch]).0 {
        finish_member(run, i, "merged");
        post_in(run, "system", &[format!("@{}", m.name), "@lead".into()], "merged", &format!("@{}'s verified work was merged into {}.", m.name, run.integration));
        file_review(run);
        return;
    }
    let files = conflict_files(&run.int_tree);
    let _ = git(&run.int_tree, &["merge", "--abort"]);
    let _ = git_id(&tree, &["merge", "--no-edit", "-q", &run.integration]);
    let left = conflict_files(&tree);
    let files = if left.trim().is_empty() { files } else { left };
    run.members[i].state = "active";
    post_in(run, "system", &[format!("@{}", m.name)], "failed", &format!(
        "@{} your branch conflicts with work already merged. The app merged {} into your copy and left conflict markers in: {}. Resolve them (keep both sides' intent), then post done again.",
        m.name, run.integration, format_files(&files)
    ));
}

fn finish_member(run: &mut Run, i: usize, state: &'static str) {
    let m = &mut run.members[i];
    (m.state, m.verify_wanted) = (state, false);
    m.pending.clear();
    if let Some(tree) = m.tree.take() {
        commit_tree(&tree, &format!("@{}: work in progress (kept when stopped)", m.name));
        if busy(m) { m.leftover = Some(tree); }
        else { cleanup_member_tree(&run.project, &tree, state == "merged", m.branch.as_deref()); }
    }
}

fn file_review(run: &mut Run) {
    let (dir, review) = (Path::new(&run.project), crate::studio_run::review_dir(Path::new(&run.project)));
    let id = |n: u32| format!("swarm-{}-{n}", run.id);
    let waiting = run.reviews > 0 && crate::studio_run::read_obj(&review.join(format!("{}.json", id(run.reviews)))).is_some_and(|i| i["status"] == "waiting");
    if !waiting { run.reviews += 1; }
    let item_id = id(run.reviews);
    let log = git(&run.int_tree, &["log", "--oneline", &format!("{}..HEAD", run.base)]).1;
    let target = git(dir, &["rev-parse", "--abbrev-ref", "HEAD"]).1;
    let merged: Vec<_> = run.members.iter().filter(|m| m.writer && m.state == "merged").map(|m| format!("@{}", m.name)).collect();
    let stage = crate::studio_run::read_run(dir).and_then(|r| r["stage"].as_str().map(str::to_string)).unwrap_or_default();
    let item = json!({
        "id": item_id, "stage": stage, "expert": "", "title": format!("Merge the team's verified work into {}", target.trim()),
        "summary": format!("Verified and merged on {} by {}. Approving merges it into {}.\n\n{}", run.integration, merged.join(", "), target.trim(), log),
        "plain": "", "media": [], "blocking": false, "status": "waiting", "note": "", "created": paths::now_secs(), "decided": 0, "replaces": "",
        "by_chat": run.lead, "swarm": run.id, "branch": run.integration,
    });
    if let Ok(_lock) = crate::fridae_lock::acquire(dir) {
        let _ = fs::create_dir_all(&review);
        let _ = crate::studio_run::write_json(&review.join(format!("{item_id}.json")), &item);
    }
}

/// Merge an approved swarm integration branch into the project's branch.
pub fn land(project: &str, item: &Value) -> String {
    let Some(branch) = item["branch"].as_str().filter(|b| b.starts_with("fridae/swarm-")) else { return String::new() };
    let dir = Path::new(project);
    if !git(dir, &["rev-parse", "-q", "--verify", branch]).0 {
        return format!("The swarm's branch {branch} is gone, so nothing was merged.");
    }
    let _ = projects::checkpoint(project, "Before merging the team's work (Fridae checkpoint)");
    if git_id(dir, &["merge", "--no-ff", "-q", "-m", &format!("Merge the team's verified work ({branch})"), branch]).0 {
        return format!("The team's verified work ({branch}) was merged into the project.");
    }
    let files = conflict_files(dir);
    let _ = git(dir, &["merge", "--abort"]);
    format!("Merging {branch} into the project conflicted ({}), so nothing was merged. Bring those files in line on the integration branch through a member, then file it again.", format_files(&files))
}

// ------------------------------------------------------------------ turn ends, resuming, the watchdog

/// Handle a member chat turn ending: act on verifier verdicts, clean leftovers, and pump parked members.
pub fn turn_ended(agent: &Agent, stopped: bool) {
    steer_left(agent);
    let mut all = runs();
    let Some(run) = all.iter_mut().find(|r| r.members.iter().any(|m| m.id == agent.id)) else { return };
    if let Some(m) = run.members.iter_mut().find(|m| m.id == agent.id) { m.woken_at = None; }
    if let Some(vi) = run.members.iter().position(|m| m.id == agent.id && m.verifies.is_some() && m.state == "active") {
        on_verdict(run, vi, &agent.last_reply(), stopped);
    }
    if let Some(m) = run.members.iter_mut().find(|m| m.id == agent.id && m.leftover.is_some()) {
        let (tree, merged, branch) = (m.leftover.take().unwrap_or_default(), m.state == "merged", m.branch.clone());
        cleanup_member_tree(&run.project, &tree, merged, branch.as_deref());
    }
    pump(run);
    write_index(&all);
}

fn pump(run: &mut Run) {
    let ceiling = ceiling();
    for m in run.members.iter_mut().filter(|m| m.woken_at.is_some() && holds(m)) { m.woken_at = None; }
    for i in 0..run.members.len() {
        let m = &run.members[i];
        if m.verify_wanted && !busy(m) && at_work(run) < ceiling && start_verifier(run, i) {
            run.members[i].verify_wanted = false;
        }
        let m = &run.members[i];
        if m.pending.is_empty() || matches!(m.state, "stopped" | "verifying") || busy(m) { continue; }
        if !m.id.is_empty() {
            let seen = live::seen(&run.id, &m.id);
            run.members[i].pending.retain(|(t, _)| *t > seen);
        }
        let m = &run.members[i];
        if m.pending.is_empty() { continue; }
        let librarian = m.role == "librarian";
        if !librarian && at_work(run) >= ceiling { continue; }
        let text = format!(
            "New on the swarm's board for you:\n{}\n\nAnswer or act on it (reply with rbx_team action 'post'), then end your turn.",
            m.pending.iter().map(|(_, l)| l.as_str()).collect::<Vec<_>>().join("\n")
        );
        let last = m.pending.iter().map(|(t, _)| *t).fold(0.0, f64::max);
        if m.id.is_empty() {
            if librarian && start_librarian(run, i, &text) {
                run.members[i].pending.clear();
                live::mark_seen(&run.id, &run.members[i].id, last);
            }
            continue;
        }
        if let Some(agent) = agents::get(&m.id) {
            let lines = std::mem::take(&mut run.members[i].pending);
            (run.members[i].nudged, run.members[i].woken_at) = (None, Some(paths::now_secs()));
            resume(&run.id, &agent, &text, lines, last);
        }
    }
}

fn resume(run_id: &str, agent: &Arc<Agent>, text: &str, lines: Vec<(f64, String)>, last: f64) {
    #[cfg(test)] { let _ = lines; live::mark_seen(run_id, &agent.id, last); SENT.lock().unwrap().push((agent.id.clone(), text.into())); }
    #[cfg(not(test))] {
        let (run_id, a, t) = (run_id.to_string(), agent.clone(), text.to_string());
        thread::spawn(move || {
            if !a.try_ask_with(&t, &Ask { app: true, ..Default::default() }, || live::mark_seen(&run_id, &a.id, last)) {
                put_back(&run_id, &a.id, lines);
            }
        });
    }
}

#[cfg_attr(test, allow(dead_code))]
fn put_back(run_id: &str, agent_id: &str, lines: Vec<(f64, String)>) {
    let mut all = runs();
    if let Some(m) = all.iter_mut().find(|r| r.id == run_id).and_then(|r| r.members.iter_mut().find(|m| m.id == agent_id)) {
        m.woken_at = None;
        m.pending.splice(0..0, lines);
    }
}

// ------------------------------------------------------------------ the Librarian's quick answers

#[cfg(test)]
pub static LIBRARIAN_ASKED: Mutex<Vec<(String, String, String)>> = Mutex::new(Vec::new());

fn librarian_asked(run: &Run, asker: &str, text: &str) {
    #[cfg(test)] LIBRARIAN_ASKED.lock().unwrap().push((run.id.clone(), asker.into(), text.into()));
    #[cfg(not(test))] {
        let (run_id, asker, text, project) = (run.id.clone(), asker.to_string(), text.to_string(), run.project.clone());
        thread::spawn(move || {
            let began = Instant::now();
            let said = librarian::answer(&text, &|parts| librarian::search_cli(&project, parts), &librarian::write, &librarian::check);
            eprintln!("librarian: answered @{asker} in {:.1} s", began.elapsed().as_secs_f64());
            librarian_answered(&run_id, &asker, &said);
        });
    }
}

fn librarian_answered(run_id: &str, asker: &str, said: &str) {
    let mut all = runs();
    let Some(run) = all.iter_mut().find(|r| r.id == run_id) else { return };
    let Some(m) = run.members.iter_mut().find(|m| m.role == "librarian") else { return };
    m.answering = m.answering.saturating_sub(1);
    let name = m.name.clone();
    post_in(run, &name, &[format!("@{asker}")], "msg", &said.replace('@', "\u{FF20}"));
    pump(run);
    write_index(&all);
}

fn start_librarian(run: &mut Run, i: usize, text: &str) -> bool {
    let (ai, model) = (run.members[i].ai.clone(), run.members[i].model.clone());
    let Some(agent) = agents::spawn_on(&team_uid('l'), "worker", "Librarian", Some(run.project.clone()), ai, model, Some(&run.lead), None) else { return false };
    (run.members[i].id, run.members[i].ai, run.members[i].model) = (agent.id.clone(), agent.ai(), agent.model());
    deliver(&agent, text, true);
    true
}

static DRAINING: Mutex<Vec<Run>> = Mutex::new(Vec::new());

fn stop_run_members(run: &mut Run) -> bool {
    let busy_agents: Vec<_> = run.members.iter().filter_map(|m| agents::get(&m.id).filter(|a| a.busy())).inspect(stop_agent).collect();
    if !busy_agents.is_empty() {
        let until = Instant::now() + paths::STOP_WAIT + paths::STOP_GRACE + Duration::from_secs(1);
        while Instant::now() < until && busy_agents.iter().any(|a| a.busy()) { thread::sleep(Duration::from_millis(100)); }
    }
    for j in 0..run.members.len() {
        if run.members[j].tree.is_some() { finish_member(run, j, "stopped"); }
    }
    let done = !run.members.iter().any(|m| m.leftover.is_some() || busy(m));
    if done { remove_tree(&run.project, &run.int_tree); }
    done
}

/// One watchdog pass over all active and draining runs (`now` in seconds).
pub fn tick(now: f64) {
    let mut dead = std::mem::take(&mut *lock(&DRAINING));
    {
        let mut all = runs();
        let mut i = 0;
        while i < all.len() {
            if agents::get(&all[i].lead).is_none() { dead.push(all.remove(i)); }
            else { watch_run(&mut all[i], now); i += 1; }
        }
        write_index(&all);
    }
    let still: Vec<_> = dead.into_iter().filter_map(|mut r| (!stop_run_members(&mut r)).then_some(r)).collect();
    if !still.is_empty() { lock(&DRAINING).extend(still); }
}

fn watch_run(run: &mut Run, now: f64) {
    for j in 0..run.members.len() {
        let m = &run.members[j];
        if !m.id.is_empty() && agents::get(&m.id).is_none() && !matches!(m.state, "merged" | "stopped") {
            let name = m.name.clone();
            finish_member(run, j, "stopped");
            post_in(run, "system", &["@lead".into()], "system", &format!("@{name}'s chat was closed, so it was stopped. Its work so far is kept on its branch."));
        }
    }
    for j in 0..run.members.len() {
        let m = &run.members[j];
        let Some(agent) = agents::get(&m.id).filter(|a| a.busy()) else { run.members[j].nudged = None; continue; };
        let (last, name, mins) = (agent.last_activity(), m.name.clone(), (SILENT / 60.0) as u64);
        match m.nudged {
            Some(at) if last > at => run.members[j].nudged = None,
            Some(at) if now - at >= SILENT => {
                stop_agent(&agent);
                finish_member(run, j, "stopped");
                post_in(run, "system", &["@lead".into()], "system", &format!("@{name} was silent for {mins} minutes after a nudge, so it was stopped. Its Studio turn and copy were released; its work so far is kept on its branch."));
            }
            None if now - last >= SILENT => {
                run.members[j].nudged = Some(now);
                post_in(run, "system", &[format!("@{name}")], "system", &format!("@{name} has shown nothing for {mins} minutes. Post a short progress note on the board, or post done if you are finished. A member that stays silent is stopped."));
            }
            _ => {}
        }
    }
    pump(run);
    wake_idle_lead(run);
    let lead_busy = agents::get(&run.lead).is_some_and(|a| a.busy());
    let anyone = run.members.iter().any(|m| busy(m) || m.answering > 0 || !m.pending.is_empty() || m.verify_wanted || m.state == "verifying");
    let open: Vec<_> = run.members.iter().filter(|m| m.writer && matches!(m.state, "active" | "failed")).map(|m| format!("@{}", m.name)).collect();
    if !lead_busy && !anyone && !open.is_empty() && run.posts > run.woke_at {
        let who = if open.len() == 1 { format!("{} has", open[0]) } else { format!("{} have", open.join(", ")) };
        let text = format!("Everyone is parked or idle, but {who} not finished. Decide what happens next: post to a member, or start what is missing.");
        post_in(run, "system", &[], "system", &text);
        run.woke_at = run.posts;
        if let Some(lead) = agents::get(&run.lead) {
            wake_lead(&lead, &format!("Fridae (swarm watchdog): {text} Read the board with rbx_team action 'board'."));
        }
    }
}

/// Watchdog loop: sleeps when idle, ticks every 3s while any run is active.
pub fn watch() {
    let (m, cv) = &*WATCH_WAKE;
    loop {
        *lock(m) = false;
        let idle = runs().is_empty();
        let mut g = lock(m);
        if idle {
            while !*g { g = cv.wait(g).unwrap_or_else(|e| e.into_inner()); }
        } else {
            g = cv.wait_timeout(g, Duration::from_secs(3)).unwrap_or_else(|e| e.into_inner()).0;
        }
        *g = false;
        drop(g);
        tick(paths::now_secs());
    }
}

// ------------------------------------------------------------------ what agents are told

/// The standing instructions of a swarm member (or a Lead with a run), or "".
pub fn member_prompt(agent_id: &str) -> String {
    let all = runs();
    if let Some(run) = all.iter().find(|r| r.lead == agent_id) {
        let list: Vec<_> = run.members.iter().map(|m| format!("@{} ({}, {})", m.name, m.role, shown_status(m))).collect();
        return format!(
            "\n\nYOUR SWARM (the experts you started work at once): {}. Every writer has its own copy and branch; the app merges \
             each verified part into {} and files an item for the user's yes. Post with rbx_team action 'post' (to \
             [\"@name\"], [\"@role\"] or [\"@all\"]). The board is a live thread: what is new on it, and anything the user writes \
             to you while you work, is shown to you at your next step, so never wait or poll for it ('wait_board' returns \
             within a minute for you). Parked members cost nothing and wake when mentioned. Ask @librarian knowledge questions \
             instead of reading whole notes.\n- Your job is to steer, and to be free for the user. Post the plan (who does what) \
             once, give the user a short update in your reply at each milestone (a part started, merged, failed, or a decision \
             needed), and answer the user first whenever they write. While your experts work, end your turn: you are woken \
             with one line when a post needs you. Do no busy work and no long waits to fill the time.",
            list.join(", "), run.integration
        );
    }
    let Some((run, m)) = all.iter().find_map(|r| r.members.iter().find(|m| m.id == agent_id).map(|m| (r, m))) else { return String::new() };
    let mut out = format!("\n\nYOU ARE @{} IN A SWARM: experts working at once for the Lead, talking on a shared board.", m.name);
    match m.role.as_str() {
        "librarian" => out += "\n- You are the Librarian, the swarm's knowledge expert. For a question, search with rbx_vault action 'search' (shelf all), read at most the best two or three sections, and answer the asker on the board (rbx_team action 'post', to the asker) in at most five lines, citing each source note's title. Never summarise a guide (shelf guides): name it and tell the asker to load it whole with rbx_guide. When nothing relevant is found, answer exactly \"not in the knowledge base\" and never make an answer up.\n- For \"remember: ...\", file it with rbx_vault action 'note' (scope game: an expert files notes for this project; what holds for every game goes to the Lead in one line). Search the notes first: when a note on that topic exists, save with its exact title and replace true, so it is updated rather than duplicated. When 'note' answers \"Not saved\" nothing was filed and it shows the existing note: if yours replaces it, file again with supersedes naming it, or with force true to keep both; replace true (its exact title) overwrites it, so use that only for a near-copy; when it lists a possible contradiction, decide which holds and file the newer again with supersedes naming the older, or leave both when both hold, and say which in your confirmation. Then confirm in one line on the board.\n- Then end your turn: you are parked at no cost until someone mentions you.",
        "verifier" => out += "\n- You verify one member's branch, checked out in your folder. Change no files. Give your verdict with rbx_team action 'post' kind 'verify' (text starting PASS or FAIL), then end your turn.",
        _ => {
            if let (Some(tree), Some(branch)) = (&m.tree, &m.branch) {
                out += &format!("\n- Your own copy of the project is {} (branch {branch}). Edit files only there; the app commits it. Never merge, rebase onto or switch to another branch, and never touch the project's main branch: the app merges your work after a verifier checks it.", tree.display());
            } else {
                out += "\n- You only read and report: change no project files.";
            }
            if crate::projects::is_game(&run.project) {
                out += "\n- Roblox Studio is one shared place: before changing it, rbx_team action 'studio_turn' op 'take'; give it back with op 'give' as soon as your Studio part is done. File work needs no turn.";
            }
            out += "\n- The board is a live thread: posts for you are shown to you at your next step while you work (no need to read the board for them). rbx_team action 'post' (to: [\"@name\"], [\"@role\"], [\"@all\"] or [\"@lead\"]; text) asks or tells another member directly; 'board' reads the recent posts; 'wait_board' waits for a post that mentions you.\n- Knowledge questions (how we do something, what the user likes, what was learned before): ask @librarian on the board rather than reading whole notes. To keep something worth knowing: post \"@librarian remember: ...\".\n- When your part is done, post kind 'done' with a one-line summary, then end your turn. When you are waiting on someone, post your question to them and end your turn: you are parked at no cost and woken when a post mentions you.";
        }
    }
    out
}

// ------------------------------------------------------------------ the page

/// GET /api/swarm?lead=<chat id>[&since=<t>]
pub fn api_get(lead: &str, since: Option<f64>) -> Value {
    let all = runs();
    let Some(run) = all.iter().find(|r| r.lead == lead) else {
        return json!({"run": null, "ceiling": ceiling(), "members": [], "board": []});
    };
    let members: Vec<_> = run.members.iter().map(|m| {
        let studio = !m.id.is_empty() && agents::get(&m.id).is_some_and(|a| a.writer().is_some());
        json!({"id": m.id, "name": m.name, "role": m.role, "status": shown_status(m), "ai": m.ai, "model": m.model, "branch": m.branch, "studio_turn": studio})
    }).collect();
    let mut board: Vec<_> = read_board(&run.id).into_iter().filter(|p| since.is_none_or(|s| p["t"].as_f64().unwrap_or(0.0) > s)).collect();
    if board.len() > PAGE_LINES { board.drain(..board.len() - PAGE_LINES); }
    json!({"run": run.id, "ceiling": ceiling(), "members": members, "board": board})
}

/// POST /api/swarm {"action": "post", "lead", "to", "text"} | {"action": "ceiling", "value"}
pub fn api_post(body: &Value) -> Value {
    match body["action"].as_str().unwrap_or("") {
        "post" => match post_as_user(body["lead"].as_str().unwrap_or(""), &str_list(&body["to"]), body["text"].as_str().unwrap_or("")) {
            Ok(()) => json!({"ok": true}),
            Err(e) => json!({"ok": false, "error": e}),
        },
        "ceiling" => match body["value"].as_i64() {
            Some(v) => json!({"ok": true, "ceiling": set_ceiling(v)}),
            None => json!({"ok": false, "ceiling": ceiling(), "error": "Give the ceiling as a number from 1 to 8."}),
        },
        _ => json!({"ok": false, "error": "Unknown action."}),
    }
}

pub(crate) mod librarian;
pub(crate) mod live;

// ------------------------------------------------------------------ the user steering a busy Lead

static STEERED: Mutex<Vec<(String, String, Ask)>> = Mutex::new(Vec::new());

/// Whether a chat is shown live-hook steering updates while leading a swarm.
pub fn steerable(agent: &Agent) -> bool { crate::caps::of(&agent.ai()).steerable_hooks && leads(&agent.id) }
/// Steer a busy Lead via the live hook, or return false to queue normally.
pub fn steer(agent: &Agent, text: &str, ask: &Ask) -> bool { steerable(agent) && steer_now(&agent.id, text, ask) }
/// Whether a chat has its live steering hook ready now.
pub fn steerable_now(agent: &Agent) -> bool { crate::caps::of(&agent.ai()).steerable_hooks && agent.steer_hook_ready() }

/// Keep a "Send now" message for the busy chat's next hook step.
pub fn steer_now(agent_id: &str, text: &str, ask: &Ask) -> bool {
    if !live::put_steer(agent_id, text) { return false; }
    lock(&STEERED).push((agent_id.into(), text.into(), ask.clone()));
    true
}

/// Re-queue any unconsumed steering messages at the front of the chat's queue when its turn ends.
pub fn steer_left(agent: &Agent) {
    let kept: Vec<(String, Ask)> = {
        let mut all = lock(&STEERED);
        let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut *all).into_iter().partition(|(id, _, _)| *id == agent.id);
        *all = rest;
        mine.into_iter().map(|(_, t, a)| (t, a)).collect()
    };
    for text in live::take_steer(&agent.id).iter().rev() {
        let ask = kept.iter().find(|(t, _)| t == text).map(|(_, a)| a.clone()).unwrap_or_default();
        agent.queue_first(text, Ask { shown: true, ..ask });
    }
}

#[cfg(test)]
pub(crate) mod tests;
