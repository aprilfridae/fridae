//! Project setup, dev, test and cleanup scripts for worktrees and running servers, as in T3 Code's `t3.json`
//! project actions with Fridae's own `fridae.json` and per-user local scripts.
//!
//! - Repo config: `<project>/fridae.json` first, then `<project>/t3.json`, `{ "scripts": [...] }` (up to 50).
//! - Local user scripts: `work/project-scripts.json`, a map from canonical project folder to scripts. A local script
//!   with the same id replaces a repo script; otherwise it is added after them.
//! - Each run starts `sh -lc <command>` (or `cmd /C` on Windows) in its own process group with the project's
//!   `FRIDAE_*` environment, captures its output (last 200 lines), detects listening ports from output and (on Linux)
//!   from the process tree's listening sockets, and announces changes on the event bus (`kind: "project_scripts"`).
//! - Lifecycle hooks: `on_worktree_created` runs setup scripts (sync ones block, async ones continue in the
//!   background), `on_chat_settled` stops `stopOnSettle` scripts and starts `runOnSettle` ones in a worktree, and
//!   `stop_for_chat` ends every script a deleted chat left running.

use std::{
    collections::{HashMap, VecDeque},
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, LazyLock, Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::paths::Start;

pub const MAX_SCRIPTS: usize = 50;
pub const MAX_NAME: usize = 60;
pub const MAX_COMMAND: usize = 2000;
pub const MAX_OUTPUT_LINES: usize = 200;
const MAX_RUNS: usize = 40;
const RUN_TIMEOUT: Duration = Duration::from_secs(300);
const POLL_EVERY: Duration = Duration::from_millis(1500);

static LOCAL_LOCK: Mutex<()> = Mutex::new(());

fn default_icon() -> String {
    "play".into()
}

fn default_true() -> bool {
    true
}

/// One project script, from `fridae.json`/`t3.json` or from this computer's local scripts.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectScript {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub command: String,
    #[serde(default = "default_icon")]
    pub icon: String,
    #[serde(rename = "runOnWorktreeCreate", default)]
    pub run_on_worktree_create: bool,
    #[serde(rename = "async", default = "default_true")]
    pub run_async: bool,
    #[serde(rename = "stopOnSettle", default)]
    pub stop_on_settle: bool,
    #[serde(rename = "runOnSettle", default)]
    pub run_on_settle: bool,
    #[serde(rename = "previewUrl", default)]
    pub preview_url: Option<String>,
    /// `"fridae.json"`, `"t3.json"` or `"local"`; set when loaded.
    #[serde(default)]
    pub source: Option<String>,
}

fn valid_icon(icon: &str) -> String {
    match icon {
        "play" | "test" | "lint" | "configure" | "build" | "debug" => icon.to_string(),
        _ => "play".to_string(),
    }
}

fn slugify(raw: &str) -> String {
    let mut out = String::new();
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    let cut: String = trimmed.chars().take(48).collect();
    let cut = cut.trim_matches('-');
    if cut.is_empty() { "script".into() } else { cut.to_string() }
}

fn truncate_chars(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

impl ProjectScript {
    fn normalized(mut self, source: Option<&str>) -> ProjectScript {
        self.name = truncate_chars(self.name.trim(), MAX_NAME).trim().to_string();
        if self.name.is_empty() {
            self.name = "Script".into();
        }
        self.command = truncate_chars(self.command.trim(), MAX_COMMAND).trim().to_string();
        self.icon = valid_icon(self.icon.trim());
        self.id = self.id.trim().to_string();
        if self.id.is_empty() {
            self.id = slugify(&self.name);
        }
        self.preview_url = self.preview_url.and_then(|u| {
            let u = u.trim().to_string();
            (!u.is_empty()).then(|| truncate_chars(&u, 500))
        });
        if let Some(src) = source {
            self.source = Some(src.to_string());
        }
        self
    }
}

/// One run of a project script, kept while running and as a recent run afterwards.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScriptRun {
    pub run_id: String,
    pub script_id: String,
    pub name: String,
    pub icon: String,
    pub project: String,
    pub cwd: String,
    pub chat_id: Option<String>,
    pub branch: Option<String>,
    pub command: String,
    pub pid: Option<u32>,
    pub status: String,
    pub exit_code: Option<i32>,
    pub started_at: f64,
    pub ended_at: Option<f64>,
    pub ports: Vec<u16>,
    pub preview_url: Option<String>,
    pub stop_on_settle: bool,
    pub output: VecDeque<String>,
    /// Lines pushed so far (including ones dropped from the front of `output`); lets the port poller
    /// read only appended lines instead of rescanning the whole buffer every tick.
    #[serde(skip)]
    output_seq: u64,
}

fn local_path() -> PathBuf {
    #[cfg(test)]
    {
        crate::paths::test_dir("project-scripts").join("project-scripts.json")
    }
    #[cfg(not(test))]
    {
        crate::paths::PATHS.work.join("project-scripts.json")
    }
}

fn local_key(project: &Path) -> String {
    fs::canonicalize(project).unwrap_or_else(|_| project.to_path_buf()).display().to_string()
}

fn read_local_unlocked() -> HashMap<String, Vec<ProjectScript>> {
    let path = local_path();
    fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str::<HashMap<String, Vec<ProjectScript>>>(&t).ok())
        .unwrap_or_default()
}

fn write_local_unlocked(map: &HashMap<String, Vec<ProjectScript>>) -> Result<(), String> {
    let path = local_path();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("Could not save local scripts: {e}"))?;
    }
    let tmp = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(map).map_err(|e| e.to_string())?;
    fs::write(&tmp, text).map_err(|e| format!("Could not save local scripts: {e}"))?;
    if let Err(e) = fs::rename(&tmp, &path) {
        let _ = fs::remove_file(&path);
        fs::rename(&tmp, &path).map_err(|_| format!("Could not save local scripts: {e}"))?;
    }
    Ok(())
}

fn local_for(project: &Path) -> Vec<ProjectScript> {
    let key = local_key(project);
    let _guard = LOCAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    read_local_unlocked().remove(&key).unwrap_or_default()
}

fn save_local_script(project: &Path, script: ProjectScript) -> Result<(), String> {
    let key = local_key(project);
    let _guard = LOCAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut map = read_local_unlocked();
    let list = map.entry(key).or_default();
    if let Some(pos) = list.iter().position(|s| s.id == script.id) {
        list[pos] = script;
    } else {
        list.push(script);
    }
    if list.len() > MAX_SCRIPTS {
        let extra = list.len() - MAX_SCRIPTS;
        list.drain(..extra);
    }
    write_local_unlocked(&map)
}

fn remove_local_script(project: &Path, id: &str) -> Result<bool, String> {
    let key = local_key(project);
    let _guard = LOCAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut map = read_local_unlocked();
    let Some(list) = map.get_mut(&key) else { return Ok(false) };
    let before = list.len();
    list.retain(|s| s.id != id);
    let removed = list.len() != before;
    if list.is_empty() {
        map.remove(&key);
    }
    if removed {
        write_local_unlocked(&map)?;
    }
    Ok(removed)
}

fn load_repo(project: &Path) -> (Vec<ProjectScript>, Option<&'static str>) {
    for name in ["fridae.json", "t3.json"] {
        let file = project.join(name);
        if !file.is_file() {
            continue;
        }
        let Ok(text) = fs::read_to_string(&file) else { continue };
        let Ok(value) = serde_json::from_str::<Value>(&text) else { continue };
        let items = value.get("scripts").and_then(Value::as_array).cloned().unwrap_or_default();
        let scripts = items
            .into_iter()
            .take(MAX_SCRIPTS)
            .filter_map(|item| serde_json::from_value::<ProjectScript>(item).ok())
            .map(|s| s.normalized(Some(name)))
            .collect();
        return (scripts, Some(name));
    }
    (Vec::new(), None)
}

fn has_config(dir: &Path) -> bool {
    dir.join("fridae.json").is_file() || dir.join("t3.json").is_file()
}

fn list_scripts_in(repo_dir: &Path, local_project: &Path) -> (Vec<ProjectScript>, Option<&'static str>) {
    let (mut scripts, config_file) = load_repo(repo_dir);
    for local in local_for(local_project) {
        let local = local.normalized(Some("local"));
        if let Some(pos) = scripts.iter().position(|s| s.id == local.id) {
            scripts[pos] = local;
        } else {
            scripts.push(local);
        }
    }
    (scripts, config_file)
}

/// The project's scripts: repo scripts first (`fridae.json`, else `t3.json`), then local scripts overlaid by id.
pub fn list_scripts(project: &Path) -> (Vec<ProjectScript>, Option<&'static str>) {
    list_scripts_in(project, project)
}

/// Scripts for a worktree run: use the worktree's own config if it has one, with local scripts keyed by the project.
fn list_scripts_for(project: &Path, worktree_folder: &Path) -> (Vec<ProjectScript>, Option<&'static str>) {
    let repo_dir = if has_config(worktree_folder) { worktree_folder } else { project };
    list_scripts_in(repo_dir, project)
}

// ------------------------------------------------------------------------------------------------ port detection

/// A port-matching pattern compiled once and kept by its source text (`None` if it cannot compile), so a run's
/// output polling never builds the same regex twice.
fn cached_regex(pattern: &str) -> Option<Regex> {
    static CACHE: LazyLock<Mutex<HashMap<String, Option<Regex>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache.entry(pattern.to_string()).or_insert_with(|| Regex::new(pattern).ok()).clone()
}

fn port_regexes() -> &'static [Regex] {
    static RES: OnceLock<Vec<Regex>> = OnceLock::new();
    RES.get_or_init(|| {
        [
            r"(?i)https?://(?:localhost|127\.0\.0\.1|0\.0\.0\.0|\[::1\]|\[::\]):(\d{2,5})",
            r"(?i)listening\s+on\s+(?:port\s+)?:?(\d{2,5})\b",
            r"(?i)\bLocal:[^\n]*?:(\d{2,5})\b",
        ]
        .into_iter()
        .filter_map(cached_regex)
        .collect()
    })
}

/// Listening ports found in output lines (common localhost URLs and "listening on" messages) and, on Linux, in the
/// listening TCP sockets of `pid` and its descendants. Deduplicated and sorted; ports below 80 or above 65535 are
/// ignored.
fn add_line_ports(ports: &mut Vec<u16>, line: &str) {
    for re in port_regexes() {
        for cap in re.captures_iter(line) {
            if let Some(m) = cap.get(1)
                && let Ok(p) = m.as_str().parse::<u32>()
                && (80..=65535).contains(&p)
                && !ports.contains(&(p as u16))
            {
                ports.push(p as u16);
            }
        }
    }
}

/// Ports found in a run's rolling output. Each appended line is matched once; ports stay known while
/// the run is alive, and a full rescan happens only when a burst outran the buffer.
#[derive(Default)]
struct OutputPorts {
    scanned: u64,
    ports: Vec<u16>,
}

impl OutputPorts {
    fn update(&mut self, lines: &VecDeque<String>, total_pushed: u64) -> Vec<u16> {
        let start = total_pushed.saturating_sub(lines.len() as u64);
        if start > self.scanned {
            self.scanned = start;
            self.ports.clear();
        }
        let skip = self.scanned.saturating_sub(start) as usize;
        for line in lines.iter().skip(skip) {
            add_line_ports(&mut self.ports, line);
        }
        self.scanned = total_pushed;
        self.ports.sort_unstable();
        self.ports.clone()
    }
}

pub fn detect_ports<I, S>(pid: Option<u32>, output_lines: I) -> Vec<u16>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut ports: Vec<u16> = Vec::new();
    for line in output_lines {
        add_line_ports(&mut ports, line.as_ref());
    }
    if let Some(pid) = pid {
        for p in socket_ports(pid) {
            if p >= 80 && !ports.contains(&p) {
                ports.push(p);
            }
        }
    }
    ports.sort_unstable();
    ports
}

#[cfg(target_os = "linux")]
fn socket_ports(pid: u32) -> Vec<u16> {
    let pids = tree_pids(pid);
    let mut inodes = std::collections::HashSet::new();
    for p in pids {
        if let Ok(fds) = fs::read_dir(format!("/proc/{p}/fd")) {
            for fd in fds.flatten() {
                if let Ok(target) = fs::read_link(fd.path()) {
                    let t = target.to_string_lossy();
                    if let Some(rest) = t.strip_prefix("socket:[")
                        && let Some(inode) = rest.strip_suffix(']')
                    {
                        inodes.insert(inode.to_string());
                    }
                }
            }
        }
    }
    if inodes.is_empty() {
        return Vec::new();
    }
    let mut ports = Vec::new();
    for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
        let Ok(text) = fs::read_to_string(table) else { continue };
        for line in text.lines().skip(1) {
            let mut cols = line.split_whitespace();
            let (Some(_sl), Some(local), Some(_rem), Some(state), Some(_tx), Some(_tr), Some(_retr), Some(_uid), Some(_timeout), Some(inode)) =
                (cols.next(), cols.next(), cols.next(), cols.next(), cols.next(), cols.next(), cols.next(), cols.next(), cols.next(), cols.next())
            else {
                continue;
            };
            if !state.eq_ignore_ascii_case("0A") {
                continue; // LISTEN
            }
            if !inodes.contains(inode) {
                continue;
            }
            if let Some((_, port_hex)) = local.rsplit_once(':')
                && let Ok(port) = u16::from_str_radix(port_hex, 16)
                && port >= 80
            {
                ports.push(port);
            }
        }
    }
    ports
}

#[cfg(not(target_os = "linux"))]
fn socket_ports(_pid: u32) -> Vec<u16> {
    Vec::new()
}

/// `pid`, its descendants by PPID and every process in its process group (POSIX `/proc/<p>/stat`).
#[cfg(target_os = "linux")]
fn tree_pids(root: u32) -> Vec<u32> {
    use std::collections::{HashMap, HashSet};
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut groups: HashMap<u32, Vec<u32>> = HashMap::new();
    let Ok(entries) = fs::read_dir("/proc") else { return vec![root] };
    for entry in entries.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok()) else { continue };
        let Ok(text) = fs::read_to_string(entry.path().join("stat")) else { continue };
        let Some(after_comm) = text.rfind(')').map(|i| &text[i + 1..]) else { continue };
        // after ")": state, ppid, pgrp, ...
        let mut fields = after_comm.split_whitespace();
        let _state = fields.next();
        let Some(ppid) = fields.next().and_then(|s| s.parse::<u32>().ok()) else { continue };
        let Some(pgrp) = fields.next().and_then(|s| s.parse::<u32>().ok()) else { continue };
        children.entry(ppid).or_default().push(pid);
        groups.entry(pgrp).or_default().push(pid);
    }
    let mut pids = vec![root];
    let mut seen = HashSet::from([root]);
    let mut i = 0;
    while i < pids.len() {
        let cur = pids[i];
        for &p in children.get(&cur).into_iter().flatten().chain(groups.get(&cur).into_iter().flatten()) {
            if seen.insert(p) {
                pids.push(p);
            }
        }
        i += 1;
    }
    pids
}

// ------------------------------------------------------------------------------------------------ process runner

type RunMap = HashMap<String, Arc<Mutex<ScriptRun>>>;

fn runs() -> &'static Mutex<RunMap> {
    static RUNS: OnceLock<Mutex<RunMap>> = OnceLock::new();
    RUNS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn running_under(tree: &Path) -> bool {
    let root = crate::chat_tree::canon(tree);
    let Ok(map) = runs().try_lock() else { return true };
    map.values().any(|run| {
        let Ok(run) = run.try_lock() else { return true };
        run.status == "running" && crate::chat_tree::canon(Path::new(&run.cwd)).starts_with(&root)
    })
}

fn lock_runs() -> std::sync::MutexGuard<'static, RunMap> {
    runs().lock().unwrap_or_else(|e| e.into_inner())
}

fn emit_fields(project: &str, chat_id: Option<&str>, run_id: &str, status: &str, ports: &[u16]) {
    crate::agents::BUS.put(
        "project_scripts",
        json!({
            "project": project,
            "chat_id": chat_id,
            "run_id": run_id,
            "status": status,
            "ports": ports,
        }),
    );
}

fn snapshot_of(arc: &Arc<Mutex<ScriptRun>>) -> ScriptRun {
    arc.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn emit_arc(arc: &Arc<Mutex<ScriptRun>>) {
    let r = snapshot_of(arc);
    emit_fields(&r.project, r.chat_id.as_deref(), &r.run_id, &r.status, &r.ports);
}

fn push_output(arc: &Arc<Mutex<ScriptRun>>, line: &str) {
    let mut r = arc.lock().unwrap_or_else(|e| e.into_inner());
    if r.output.len() >= MAX_OUTPUT_LINES {
        r.output.pop_front();
    }
    r.output.push_back(line.to_string());
    r.output_seq = r.output_seq.saturating_add(1);
}

fn prune_finished(map: &mut RunMap) {
    while map.len() > MAX_RUNS {
        let oldest = map
            .iter()
            .filter_map(|(id, arc)| {
                let r = arc.lock().unwrap_or_else(|e| e.into_inner());
                (r.status != "running").then(|| (id.clone(), r.ended_at.unwrap_or(r.started_at)))
            })
            .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        match oldest {
            Some((id, _)) => {
                map.remove(&id);
            }
            None => break,
        }
    }
}

fn poll_ports(arc: Arc<Mutex<ScriptRun>>, run_id: String) {
    let mut output_ports = OutputPorts::default();
    loop {
        thread::sleep(POLL_EVERY);
        let (pid, mut ports) = {
            let r = arc.lock().unwrap_or_else(|e| e.into_inner());
            if r.status != "running" {
                break;
            }
            (r.pid, output_ports.update(&r.output, r.output_seq))
        };
        if let Some(pid) = pid {
            for p in socket_ports(pid) {
                if p >= 80 && !ports.contains(&p) {
                    ports.push(p);
                }
            }
        }
        ports.sort_unstable();
        let changed = {
            let mut r = arc.lock().unwrap_or_else(|e| e.into_inner());
            if r.status == "running" && r.ports != ports {
                r.ports = ports;
                true
            } else {
                false
            }
        };
        if changed {
            let r = snapshot_of(&arc);
            emit_fields(&r.project, r.chat_id.as_deref(), &run_id, &r.status, &r.ports);
        }
    }
}

fn spawn_run(project: &Path, cwd: &Path, script: &ProjectScript, chat_id: Option<&str>, branch: Option<&str>) -> Result<String, String> {
    let command = script.command.trim();
    if command.is_empty() {
        return Err("This script has no command.".into());
    }
    if !cwd.is_dir() {
        return Err(format!("The folder {} isn't there.", cwd.display()));
    }
    let run_id = format!("sr-{}", crate::paths::random_hex(8));
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/C", command]);
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-lc", command]);
        c
    };
    cmd.current_dir(cwd)
        .env("FRIDAE_PROJECT_ROOT", project)
        .env("FRIDAE_WORKTREE_PATH", cwd)
        .env("FRIDAE_BRANCH", branch.unwrap_or(""))
        .env("FRIDAE_CHAT_ID", chat_id.unwrap_or(""))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::paths::quiet(&mut cmd);
    crate::paths::own_group(&mut cmd);
    let mut child = cmd.start().map_err(|e| format!("Could not start the script: {e}"))?;
    let pid = child.id();

    let run = ScriptRun {
        run_id: run_id.clone(),
        script_id: script.id.clone(),
        name: script.name.clone(),
        icon: script.icon.clone(),
        project: project.display().to_string(),
        cwd: cwd.display().to_string(),
        chat_id: chat_id.map(str::to_string),
        branch: branch.map(str::to_string),
        command: command.to_string(),
        pid: Some(pid),
        status: "running".into(),
        exit_code: None,
        started_at: crate::paths::now_secs(),
        ended_at: None,
        ports: Vec::new(),
        preview_url: script.preview_url.clone(),
        stop_on_settle: script.stop_on_settle,
        output: VecDeque::new(),
        output_seq: 0,
    };
    let arc = Arc::new(Mutex::new(run));
    {
        let mut map = lock_runs();
        map.insert(run_id.clone(), arc.clone());
        prune_finished(&mut map);
    }
    crate::procs::record("script", pid);

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let out_arc = arc.clone();
    let err_arc = arc.clone();
    let out_thread = stdout.map(|s| {
        thread::spawn(move || {
            for line in BufReader::new(s).lines().map_while(Result::ok) {
                push_output(&out_arc, &line);
            }
        })
    });
    let err_thread = stderr.map(|s| {
        thread::spawn(move || {
            for line in BufReader::new(s).lines().map_while(Result::ok) {
                push_output(&err_arc, &line);
            }
        })
    });

    let poll_arc = arc.clone();
    let poll_id = run_id.clone();
    thread::spawn(move || poll_ports(poll_arc, poll_id));

    let wait_arc = arc.clone();
    thread::spawn(move || {
        let status = child.wait();
        if let Some(t) = out_thread {
            let _ = t.join();
        }
        if let Some(t) = err_thread {
            let _ = t.join();
        }
        crate::procs::forget(pid);
        let success = status.as_ref().is_ok_and(|s| s.success());
        let code = status.as_ref().ok().and_then(|s| s.code());
        let (snapshot, was_running) = {
            let mut r = wait_arc.lock().unwrap_or_else(|e| e.into_inner());
            let was_running = r.status == "running";
            r.exit_code = code;
            if was_running {
                r.status = if success { "ok".into() } else { "failed".into() };
                r.ended_at = Some(crate::paths::now_secs());
                let lines: Vec<String> = r.output.iter().cloned().collect();
                let mut ports = r.ports.clone();
                for p in detect_ports(None, lines.iter().map(String::as_str)) {
                    if !ports.contains(&p) {
                        ports.push(p);
                    }
                }
                ports.sort_unstable();
                r.ports = ports;
            }
            (r.clone(), was_running)
        };
        if was_running {
            emit_fields(&snapshot.project, snapshot.chat_id.as_deref(), &snapshot.run_id, &snapshot.status, &snapshot.ports);
        }
    });

    emit_arc(&arc);
    Ok(run_id)
}

fn get_run(run_id: &str) -> Option<ScriptRun> {
    let arc = { lock_runs().get(run_id).cloned() }?;
    Some(snapshot_of(&arc))
}

fn list_runs(project: &str) -> Vec<ScriptRun> {
    let arcs: Vec<Arc<Mutex<ScriptRun>>> = {
        let map = lock_runs();
        map.values()
            .filter(|arc| {
                let r = arc.lock().unwrap_or_else(|e| e.into_inner());
                project.is_empty() || crate::projects::same(&r.project, project)
            })
            .cloned()
            .collect()
    };
    let mut out: Vec<ScriptRun> = arcs.iter().map(snapshot_of).collect();
    out.sort_by(|a, b| b.started_at.partial_cmp(&a.started_at).unwrap_or(std::cmp::Ordering::Equal));
    out
}

/// Stop one running script: its whole process tree is ended and its status becomes `"stopped"`.
pub fn stop_run(run_id: &str) -> bool {
    let Some(arc) = ({ lock_runs().get(run_id).cloned() }) else { return false };
    let (pid, snapshot) = {
        let mut r = arc.lock().unwrap_or_else(|e| e.into_inner());
        if r.status != "running" {
            return false;
        }
        r.status = "stopped".into();
        r.ended_at = Some(crate::paths::now_secs());
        (r.pid, r.clone())
    };
    if let Some(pid) = pid {
        crate::paths::end_trees(&[pid]);
        crate::procs::forget(pid);
    }
    emit_fields(&snapshot.project, snapshot.chat_id.as_deref(), &snapshot.run_id, &snapshot.status, &snapshot.ports);
    true
}

fn wait_run(run_id: &str, timeout: Duration) -> Option<ScriptRun> {
    let deadline = Instant::now() + timeout;
    loop {
        let Some(r) = get_run(run_id) else { return None };
        if r.status != "running" {
            return Some(r);
        }
        if Instant::now() >= deadline {
            stop_run(run_id);
            return get_run(run_id);
        }
        thread::sleep(Duration::from_millis(40));
    }
}

fn run_and_wait(project: &Path, cwd: &Path, script: &ProjectScript, chat_id: Option<&str>, branch: Option<&str>, timeout: Duration) -> Result<ScriptRun, String> {
    let run_id = spawn_run(project, cwd, script, chat_id, branch)?;
    wait_run(&run_id, timeout).ok_or_else(|| "The script run disappeared.".to_string())
}

fn setup_summary(script: &ProjectScript, result: Result<ScriptRun, String>) -> String {
    match result {
        Ok(r) if r.status == "ok" => format!("Ran setup script '{}'", script.name),
        Ok(r) => {
            let last = r.output.iter().rev().find(|l| !l.trim().is_empty()).cloned().unwrap_or_default();
            let code = r.exit_code.map(|c| c.to_string()).unwrap_or_else(|| if r.status == "stopped" { "stopped".into() } else { "1".into() });
            format!("Setup script '{}' failed (exit {}): {}", script.name, code, last.trim())
        }
        Err(e) => format!("Setup script '{}' failed: {}", script.name, e),
    }
}

// ------------------------------------------------------------------------------------------------ lifecycle hooks

/// Right after a chat's worktree was made: run every `runOnWorktreeCreate` script, blocking for synchronous ones
/// (`async: false`) and leaving asynchronous ones in the background. Returns the summary lines for `tree_note`.
pub fn on_worktree_created(project: &Path, worktree_folder: &Path, chat_id: Option<&str>, branch: Option<&str>) -> Option<String> {
    let (scripts, _) = list_scripts_for(project, worktree_folder);
    let setup: Vec<ProjectScript> = scripts.into_iter().filter(|s| s.run_on_worktree_create).collect();
    if setup.is_empty() {
        return None;
    }
    let mut notes = Vec::new();
    for script in setup {
        if script.run_async {
            match spawn_run(project, worktree_folder, &script, chat_id, branch) {
                Ok(_) => notes.push(format!("Started setup script '{}'", script.name)),
                Err(e) => notes.push(format!("Setup script '{}' failed: {}", script.name, e)),
            }
        } else {
            let result = run_and_wait(project, worktree_folder, &script, chat_id, branch, RUN_TIMEOUT);
            notes.push(setup_summary(&script, result));
        }
    }
    (!notes.is_empty()).then(|| notes.join("\n"))
}

/// When a chat settles: stop its running `stopOnSettle` scripts, and in a worktree run its `runOnSettle` scripts
/// sequentially in the background.
pub fn on_chat_settled(chat_id: &str, project: Option<&Path>, worktree_folder: Option<&Path>, is_worktree: bool) {
    let to_stop: Vec<String> = {
        let map = lock_runs();
        map.iter()
            .filter_map(|(id, arc)| {
                let r = arc.lock().unwrap_or_else(|e| e.into_inner());
                (r.status == "running" && r.chat_id.as_deref() == Some(chat_id) && r.stop_on_settle).then(|| id.clone())
            })
            .collect()
    };
    for id in to_stop {
        stop_run(&id);
    }
    if !is_worktree {
        return;
    }
    let (Some(project), Some(worktree_folder)) = (project, worktree_folder) else { return };
    let (project, worktree_folder, chat_id) = (project.to_path_buf(), worktree_folder.to_path_buf(), chat_id.to_string());
    thread::spawn(move || {
        let (scripts, _) = list_scripts_for(&project, &worktree_folder);
        for script in scripts.into_iter().filter(|s| s.run_on_settle) {
            let _ = run_and_wait(&project, &worktree_folder, &script, Some(&chat_id), None, RUN_TIMEOUT);
        }
    });
}

/// Stop every running script started by this chat (when the chat is deleted).
pub fn stop_for_chat(chat_id: &str) {
    let to_stop: Vec<String> = {
        let map = lock_runs();
        map.iter()
            .filter_map(|(id, arc)| {
                let r = arc.lock().unwrap_or_else(|e| e.into_inner());
                (r.status == "running" && r.chat_id.as_deref() == Some(chat_id)).then(|| id.clone())
            })
            .collect()
    };
    for id in to_stop {
        stop_run(&id);
    }
}

// ------------------------------------------------------------------------------------------------ HTTP API

fn api_get_for(project: &Path, project_str: &str) -> Value {
    let (scripts, config_file) = list_scripts(project);
    let runs = list_runs(project_str);
    json!({"ok": true, "scripts": scripts, "runs": runs, "config_file": config_file})
}

/// `GET /api/project-scripts?project=...&chat=...`
pub fn api_get(project: &str, _chat: Option<&str>) -> Value {
    let project = project.trim();
    if project.is_empty() {
        return json!({"ok": true, "scripts": [], "runs": [], "config_file": null});
    }
    api_get_for(Path::new(project), project)
}

fn body_run(body: &Value) -> Value {
    let project = body["project"].as_str().unwrap_or("").trim();
    if project.is_empty() {
        return json!({"ok": false, "error": "No project folder was given."});
    }
    let script_id = body["scriptId"]
        .as_str()
        .or_else(|| body["script_id"].as_str())
        .or_else(|| body["id"].as_str())
        .unwrap_or("")
        .trim();
    if script_id.is_empty() {
        return json!({"ok": false, "error": "No script was chosen."});
    }
    let project_path = Path::new(project);
    let cwd = body["cwd"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(PathBuf::from).unwrap_or_else(|| project_path.to_path_buf());
    let (scripts, _) = list_scripts_for(project_path, &cwd);
    let Some(script) = scripts.into_iter().find(|s| s.id == script_id) else {
        return json!({"ok": false, "error": "That script is no longer in the project's scripts."});
    };
    let chat_id = body["chat"].as_str().map(str::trim).filter(|s| !s.is_empty());
    let branch = body["branch"].as_str().map(str::trim).filter(|s| !s.is_empty());
    match spawn_run(project_path, &cwd, &script, chat_id, branch) {
        Ok(run_id) => {
            let run = get_run(&run_id);
            json!({"ok": true, "run_id": run_id, "run": run})
        }
        Err(e) => json!({"ok": false, "error": e}),
    }
}

fn body_save(body: &Value) -> Value {
    let project = body["project"].as_str().unwrap_or("").trim();
    if project.is_empty() {
        return json!({"ok": false, "error": "No project folder was given."});
    }
    let path = Path::new(project);
    let remove = body["remove"].as_bool() == Some(true) || body["delete"].as_bool() == Some(true);
    if remove {
        let id = body["id"]
            .as_str()
            .or_else(|| body["scriptId"].as_str())
            .or_else(|| body["script"]["id"].as_str())
            .unwrap_or("")
            .trim();
        if id.is_empty() {
            return json!({"ok": false, "error": "No script was chosen."});
        }
        match remove_local_script(path, id) {
            Ok(_) => return api_get_for(path, project),
            Err(e) => return json!({"ok": false, "error": e}),
        }
    }
    let raw = &body["script"];
    if !raw.is_object() {
        return json!({"ok": false, "error": "No script was given."});
    }
    let Ok(script) = serde_json::from_value::<ProjectScript>(raw.clone()) else {
        return json!({"ok": false, "error": "That script could not be read."});
    };
    let mut script = script.normalized(Some("local"));
    script.source = Some("local".into());
    if script.command.is_empty() {
        return json!({"ok": false, "error": "A script needs a command."});
    }
    match save_local_script(path, script) {
        Ok(()) => api_get_for(path, project),
        Err(e) => json!({"ok": false, "error": e}),
    }
}

fn body_clear(body: &Value) -> Value {
    let mut map = lock_runs();
    if let Some(id) = body["runId"].as_str().or_else(|| body["run_id"].as_str()).map(str::trim).filter(|s| !s.is_empty()) {
        map.remove(id);
        return json!({"ok": true});
    }
    let project = body["project"].as_str().unwrap_or("").trim();
    map.retain(|_, arc| {
        let r = arc.lock().unwrap_or_else(|e| e.into_inner());
        r.status == "running" || (!project.is_empty() && !crate::projects::same(&r.project, project))
    });
    json!({"ok": true})
}

/// `POST /api/project-scripts` with `action`: `"run"`, `"stop"`, `"logs"`, `"save"` or `"clear"`.
pub fn api_post(body: &Value) -> Value {
    match body["action"].as_str().unwrap_or("") {
        "run" => body_run(body),
        "stop" => {
            let id = body["runId"].as_str().or_else(|| body["run_id"].as_str()).unwrap_or("").trim();
            if id.is_empty() {
                return json!({"ok": false, "error": "No run was given."});
            }
            if stop_run(id) {
                json!({"ok": true, "run": get_run(id)})
            } else {
                json!({"ok": false, "error": "That script isn't running."})
            }
        }
        "logs" => {
            let id = body["runId"].as_str().or_else(|| body["run_id"].as_str()).unwrap_or("").trim();
            match get_run(id) {
                Some(r) => json!({"ok": true, "run_id": r.run_id, "status": r.status, "ports": r.ports, "output": r.output}),
                None => json!({"ok": false, "error": "That run is gone."}),
            }
        }
        "save" => body_save(body),
        "clear" => body_clear(body),
        _ => json!({"ok": false, "error": "Unknown action."}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SEQ: AtomicUsize = AtomicUsize::new(0);

    fn fresh_dir(label: &str) -> PathBuf {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        let dir = crate::paths::test_dir("project-scripts").join(format!("{label}-{n}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn wait_until(ms: u64, mut f: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_millis(ms);
        loop {
            if f() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(25));
        }
    }

    #[test]
    fn fridae_json_wins_over_t3_json_and_unknown_fields_are_tolerated() {
        let dir = fresh_dir("repo-config");
        fs::write(
            dir.join("fridae.json"),
            r#"{ "$schema": "https://example.test/schema.json", "iconPath": "icons", "scripts": [
                { "name": "Dev Server!", "command": "echo dev", "icon": "configure", "runOnWorktreeCreate": true, "async": false, "extraField": 1 },
                { "id": "custom-id", "name": "Test", "command": "echo test", "icon": "bogus" }
            ] }"#,
        )
        .unwrap();
        fs::write(dir.join("t3.json"), r#"{ "scripts": [{ "name": "Other", "command": "echo t3" }] }"#).unwrap();
        let (scripts, config_file) = list_scripts(&dir);
        assert_eq!(config_file, Some("fridae.json"));
        assert_eq!(scripts.len(), 2);
        assert_eq!(scripts[0].id, "dev-server");
        assert_eq!(scripts[0].source.as_deref(), Some("fridae.json"));
        assert_eq!(scripts[0].icon, "configure");
        assert!(scripts[0].run_on_worktree_create);
        assert!(!scripts[0].run_async);
        assert_eq!(scripts[1].id, "custom-id");
        assert_eq!(scripts[1].icon, "play");
        assert!(scripts[1].run_async, "async defaults to true");

        fs::remove_file(dir.join("fridae.json")).unwrap();
        let (scripts, config_file) = list_scripts(&dir);
        assert_eq!(config_file, Some("t3.json"));
        assert_eq!(scripts.len(), 1);
        assert_eq!(scripts[0].name, "Other");
        assert_eq!(scripts[0].source.as_deref(), Some("t3.json"));
        assert_eq!(scripts[0].icon, "play");
    }

    #[test]
    fn local_scripts_overlay_repo_scripts_and_persist() {
        let dir = fresh_dir("local-overlay");
        fs::write(
            dir.join("fridae.json"),
            r#"{ "scripts": [
                { "id": "dev", "name": "Dev", "command": "echo repo", "icon": "play" },
                { "id": "lint", "name": "Lint", "command": "echo lint", "icon": "lint" }
            ] }"#,
        )
        .unwrap();
        let project = dir.display().to_string();

        // Override the repo's "dev" and add a new local script.
        let r = api_post(&json!({
            "action": "save",
            "project": project,
            "script": { "id": "dev", "name": "Dev local", "command": "echo local", "icon": "build", "stopOnSettle": true }
        }));
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(r["config_file"], "fridae.json");
        let r = api_post(&json!({
            "action": "save",
            "project": project,
            "script": { "name": "Preview!", "command": "echo preview", "previewUrl": "http://localhost:3000" }
        }));
        assert_eq!(r["ok"], true, "{r}");

        let r = api_get(&project, None);
        let scripts = r["scripts"].as_array().unwrap();
        assert_eq!(scripts.len(), 3);
        let dev = scripts.iter().find(|s| s["id"] == "dev").unwrap();
        assert_eq!(dev["name"], "Dev local");
        assert_eq!(dev["command"], "echo local");
        assert_eq!(dev["source"], "local");
        let lint = scripts.iter().find(|s| s["id"] == "lint").unwrap();
        assert_eq!(lint["source"], "fridae.json");
        let preview = scripts.iter().find(|s| s["id"] == "preview").unwrap();
        assert_eq!(preview["source"], "local");
        assert_eq!(preview["previewUrl"], "http://localhost:3000");
        assert_eq!(preview["runOnWorktreeCreate"], false);
        assert_eq!(preview["async"], true);

        // Stored in the local map under the canonical project path.
        let map = read_local_unlocked();
        let key = local_key(&dir);
        assert!(map.get(&key).is_some_and(|l| l.len() == 2));

        // Removing the local override brings the repo script back.
        let r = api_post(&json!({"action": "save", "project": project, "remove": true, "id": "dev"}));
        assert_eq!(r["ok"], true, "{r}");
        let (scripts, _) = list_scripts(&dir);
        let dev = scripts.iter().find(|s| s.id == "dev").unwrap();
        assert_eq!(dev.command, "echo repo");
        assert_eq!(dev.source.as_deref(), Some("fridae.json"));
        let _ = api_post(&json!({"action": "save", "project": project, "remove": true, "id": "preview"}));
    }

    #[test]
    fn detect_ports_parses_common_formats_and_dedups() {
        let lines = vec![
            "ready - started server on http://localhost:4321",
            "➜  Local:   http://127.0.0.1:3000/",
            "http://0.0.0.0:3000 is also up",
            "Listening on :5173",
            "listening on port 8080",
            "http://[::1]:9000/",
            "too small http://localhost:79",
            "too big http://localhost:70000",
            "Local: some address :4321",
        ];
        let ports = detect_ports(None, lines);
        assert_eq!(ports, vec![3000, 4321, 5173, 8080, 9000]);
    }

    #[test]
    fn output_ports_reads_only_appended_lines_and_rescans_after_rollover() {
        let mut out = VecDeque::new();
        let mut total = 0u64;
        let mut tracker = OutputPorts::default();
        let mut push = |lines: &mut VecDeque<String>, total: &mut u64, line: &str| {
            lines.push_back(line.to_string());
            *total += 1;
        };

        push(&mut out, &mut total, "starting dev server");
        assert!(tracker.update(&out, total).is_empty());
        assert_eq!(tracker.scanned, 1);
        push(&mut out, &mut total, "Local: http://localhost:5173/");
        assert_eq!(tracker.update(&out, total), vec![5173]);
        assert_eq!(tracker.scanned, 2, "only the new line was read");

        // Evicting old lines one at a time (the normal rolling buffer) keeps the port already seen.
        for i in 0..30 {
            push(&mut out, &mut total, &format!("line {i}"));
            if out.len() > 4 {
                out.pop_front();
            }
            assert_eq!(tracker.update(&out, total), vec![5173]);
        }
        // A burst that drops lines the tracker never read rescans the buffer it has left.
        for line in ["burst 1", "burst 2", "burst 3", "listening on port 8080", "http://127.0.0.1:9000"] {
            push(&mut out, &mut total, line);
            if out.len() > 4 {
                out.pop_front();
            }
        }
        assert_eq!(tracker.update(&out, total), vec![8080, 9000]);
        assert_eq!(detect_ports(None, out.iter().map(String::as_str)), vec![8080, 9000]);
    }

    #[test]
    fn runs_script_captures_output_and_port() {
        let dir = fresh_dir("run-fast");
        let project = dir.display().to_string();
        let r = api_post(&json!({
            "action": "save",
            "project": project,
            "script": { "name": "Serve", "command": if cfg!(windows) { "echo Listening on http://localhost:4321&echo hello&exit /b 0" } else { "echo 'Listening on http://localhost:4321'; echo hello; exit 0" } }
        }));
        assert_eq!(r["ok"], true, "{r}");
        let script_id = r["scripts"].as_array().unwrap().iter().find(|s| s["name"] == "Serve").unwrap()["id"].as_str().unwrap().to_string();

        let run = api_post(&json!({"action": "run", "project": project, "scriptId": script_id}));
        assert_eq!(run["ok"], true, "{run}");
        let run_id = run["run_id"].as_str().unwrap().to_string();
        assert!(wait_until(8000, || {
            get_run(&run_id).is_some_and(|r| r.status != "running")
        }));
        let done = get_run(&run_id).unwrap();
        assert_eq!(done.status, "ok", "{done:?}");
        assert_eq!(done.exit_code, Some(0));
        assert!(done.output.iter().any(|l| l.contains("Listening on http://localhost:4321")));
        assert!(done.output.iter().any(|l| l == "hello"));
        assert_eq!(done.ports, vec![4321]);
        assert_eq!(done.script_id, script_id);
        assert!(done.ended_at.is_some());
        assert_eq!(api_get(&project, None)["runs"].as_array().unwrap().len(), 1);
        let _ = api_post(&json!({"action": "save", "project": project, "remove": true, "id": script_id}));
        let _ = api_post(&json!({"action": "clear", "runId": run_id}));
    }

    #[test]
    fn failed_script_records_exit_code() {
        let dir = fresh_dir("run-fail");
        let project = dir.display().to_string();
        let r = api_post(&json!({
            "action": "save",
            "project": project,
            "script": { "id": "broken", "name": "Broken", "command": if cfg!(windows) { "1>&2 echo oops&exit /b 7" } else { "echo oops >&2; exit 7" } }
        }));
        assert_eq!(r["ok"], true, "{r}");
        let run = api_post(&json!({"action": "run", "project": project, "scriptId": "broken"}));
        let run_id = run["run_id"].as_str().unwrap().to_string();
        assert!(wait_until(8000, || get_run(&run_id).is_some_and(|r| r.status != "running")));
        let done = get_run(&run_id).unwrap();
        assert_eq!(done.status, "failed");
        assert_eq!(done.exit_code, Some(7));
        assert!(done.output.iter().any(|l| l.contains("oops")));
        let logs = api_post(&json!({"action": "logs", "runId": run_id}));
        assert_eq!(logs["status"], "failed");
        assert_eq!(logs["output"][0], "oops");
        let _ = api_post(&json!({"action": "save", "project": project, "remove": true, "id": "broken"}));
    }

    #[test]
    fn long_running_script_stops_cleanly() {
        let dir = fresh_dir("run-stop");
        let project = dir.display().to_string();
        let r = api_post(&json!({
            "action": "save",
            "project": project,
            "script": { "id": "sleeper", "name": "Sleeper", "command": if cfg!(windows) { "echo started&ping -n 31 127.0.0.1 >nul" } else { "echo started; sleep 30" }, "stopOnSettle": true }
        }));
        assert_eq!(r["ok"], true, "{r}");
        let run = api_post(&json!({"action": "run", "project": project, "scriptId": "sleeper", "chat": "chat-stop-test"}));
        assert_eq!(run["ok"], true, "{run}");
        let run_id = run["run_id"].as_str().unwrap().to_string();
        let pid = wait_until(4000, || get_run(&run_id).and_then(|r| r.pid).is_some()).then(|| get_run(&run_id).unwrap().pid.unwrap()).unwrap();
        assert_eq!(get_run(&run_id).unwrap().status, "running");
        assert!(wait_until(4000, || get_run(&run_id).is_some_and(|r| r.output.iter().any(|l| l == "started"))));
        let stopped = api_post(&json!({"action": "stop", "runId": run_id}));
        assert_eq!(stopped["ok"], true, "{stopped}");
        assert_eq!(get_run(&run_id).unwrap().status, "stopped");
        // The process (and its process group) is gone.
        assert!(wait_until(3000, || {
            !Command::new("kill").arg("-0").arg(pid.to_string()).stderr(Stdio::null()).run_status().is_ok_and(|s| s.success())
        }));
        assert!(!stop_run(&run_id));
        let _ = api_post(&json!({"action": "save", "project": project, "remove": true, "id": "sleeper"}));
    }

    #[test]
    fn on_chat_settled_stops_and_runs_settle_scripts() {
        let dir = fresh_dir("settle");
        fs::write(
            dir.join("fridae.json"),
            json!({ "scripts": [
                { "id": "stay", "name": "Stay", "command": if cfg!(windows) { "echo up&ping -n 31 127.0.0.1 >nul" } else { "echo up; sleep 30" }, "stopOnSettle": true },
                { "id": "stay-other", "name": "Other chat", "command": if cfg!(windows) { "echo other&ping -n 31 127.0.0.1 >nul" } else { "echo other; sleep 30" }, "stopOnSettle": true },
                { "id": "clean", "name": "Clean", "command": "echo cleaned > settle-marker.txt", "runOnSettle": true }
            ] }).to_string(),
        )
        .unwrap();
        let project = dir.display().to_string();
        let a = api_post(&json!({"action": "run", "project": project, "scriptId": "stay", "chat": "chat-settle-a"}));
        let b = api_post(&json!({"action": "run", "project": project, "scriptId": "stay-other", "chat": "chat-settle-b"}));
        let (a_id, b_id) = (a["run_id"].as_str().unwrap().to_string(), b["run_id"].as_str().unwrap().to_string());
        assert!(wait_until(4000, || get_run(&a_id).is_some_and(|r| r.status == "running") && get_run(&b_id).is_some_and(|r| r.status == "running")));

        let worktree = fresh_dir("settle-worktree");
        on_chat_settled("chat-settle-a", Some(&dir), Some(&worktree), true);
        assert_eq!(get_run(&a_id).unwrap().status, "stopped");
        assert_eq!(get_run(&b_id).unwrap().status, "running", "another chat's server stays");
        assert!(wait_until(6000, || worktree.join("settle-marker.txt").is_file()), "runOnSettle script ran in the worktree");

        stop_for_chat("chat-settle-b");
        assert_eq!(get_run(&b_id).unwrap().status, "stopped");
        let _ = stop_run(&b_id);
    }

    #[test]
    fn on_worktree_created_runs_sync_then_async_setup() {
        let dir = fresh_dir("setup-project");
        let worktree = fresh_dir("setup-worktree");
        fs::write(
            dir.join("fridae.json"),
            json!({ "scripts": [
                {
                  "name": "Setup",
                  "command": if cfg!(windows) { "echo %FRIDAE_WORKTREE_PATH%^|%FRIDAE_PROJECT_ROOT%^|%FRIDAE_BRANCH%^|%FRIDAE_CHAT_ID%>env.txt&echo synced>setup-marker.txt" } else { "printf '%s|%s|%s|%s' \"$FRIDAE_WORKTREE_PATH\" \"$FRIDAE_PROJECT_ROOT\" \"$FRIDAE_BRANCH\" \"$FRIDAE_CHAT_ID\" > env.txt; echo synced > setup-marker.txt" },
                  "icon": "configure",
                  "runOnWorktreeCreate": true,
                  "async": false
                },
                {
                  "name": "Boot",
                  "command": "echo booted > boot-marker.txt",
                  "runOnWorktreeCreate": true,
                  "async": true
                },
                {
                  "name": "Never",
                  "command": "echo nope > never-marker.txt"
                }
              ] }).to_string(),
        )
        .unwrap();
        let summary = on_worktree_created(&dir, &worktree, Some("chat-setup"), Some("fridae/setup-test"));
        let summary = summary.expect("a summary for the setups");
        assert!(summary.contains("Ran setup script 'Setup'"), "{summary}");
        assert!(summary.contains("Started setup script 'Boot'"), "{summary}");
        // The synchronous script completed before on_worktree_created returned.
        assert_eq!(fs::read_to_string(worktree.join("setup-marker.txt")).unwrap().trim(), "synced");
        let env = fs::read_to_string(worktree.join("env.txt")).unwrap();
        let expected = format!("{}|{}|{}|{}", worktree.display(), dir.display(), "fridae/setup-test", "chat-setup");
        assert_eq!(env.trim_end(), expected);
        // The asynchronous script runs in the background.
        assert!(wait_until(6000, || worktree.join("boot-marker.txt").is_file()), "async setup script wrote its marker");
        assert_eq!(fs::read_to_string(worktree.join("boot-marker.txt")).unwrap().trim(), "booted");
        // A script without runOnWorktreeCreate did not run.
        thread::sleep(Duration::from_millis(150));
        assert!(!worktree.join("never-marker.txt").exists());
        // Wait for the background setup run to finish before leaving the test.
        assert!(wait_until(6000, || list_runs(&dir.display().to_string()).iter().all(|r| r.status != "running")));
    }

    #[test]
    fn sync_setup_failure_is_reported() {
        let dir = fresh_dir("setup-fail-project");
        let worktree = fresh_dir("setup-fail-worktree");
        fs::write(
            dir.join("t3.json"),
            json!({ "scripts": [
                { "name": "Setup", "command": if cfg!(windows) { "1>&2 echo broken&exit /b 3" } else { "echo broken >&2; exit 3" }, "runOnWorktreeCreate": true, "async": false }
            ] }).to_string(),
        )
        .unwrap();
        let summary = on_worktree_created(&dir, &worktree, None, None).unwrap();
        assert!(summary.contains("Setup script 'Setup' failed (exit 3)"), "{summary}");
        assert!(summary.contains("broken"), "{summary}");
    }
}
