//! Disk Cleanup feature: read-only dry-run scanner, safe-only and opt-in deletion,
//! hard safety guards (audio, open chats, symlinks, live install, newest rollback, active deploys),
//! automatic 5-day / low-disk (<5 GB) scheduler, and persistent run logging.

pub(crate) mod safety;
pub(crate) mod scan;
#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};

use crate::chat_db::ChatDb;
use crate::prelude::*;
use safety::{CleanupEnv, check_deletable, newest_rollback_dir, normalize, safe_remove_path};
use scan::{
    CAT_BUILD_CACHES, CAT_CLI_LOGS, CAT_DOCKER_IMAGES, CAT_OLD_RELEASES, CAT_STALE_WORKTREES,
    ChatInfo, DockerProbe, ItemKind, ScanReport, SystemDocker, scan_with_env, tree_path_from_json,
};

pub(crate) const DEFAULT_INTERVAL_DAYS: u64 = 5;
pub(crate) const MIN_INTERVAL_DAYS: u64 = 1;
pub(crate) const MAX_INTERVAL_DAYS: u64 = 90;
pub(crate) const DEFAULT_LOW_DISK_GB: f64 = 5.0;
pub(crate) const MIN_LOW_DISK_GB: f64 = 1.0;
pub(crate) const MAX_LOW_DISK_GB: f64 = 50.0;
const LOW_DISK_COOLDOWN_SECS: f64 = 6.0 * 3600.0;
const SCHEDULER_CHECK_SECS: u64 = 1800;
const INITIAL_DELAY_SECS: u64 = 90;
const LOG_FILE: &str = "cleanup-log.jsonl";
const MAX_RECENT_LOGS: usize = 30;
const GB_BYTES: f64 = 1_000_000_000.0;

static STARTED: AtomicBool = AtomicBool::new(false);
static WAKE: (Mutex<u64>, Condvar) = (Mutex::new(0), Condvar::new());
static RUN_LOCK: Mutex<()> = Mutex::new(());

/// Persisted cleanup settings (under `config.json` key `"cleanup"`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct CleanupSettings {
    pub auto_enabled: bool,
    pub interval_days: u64,
    pub low_disk_gb: f64,
    pub last_run_at: Option<f64>,
    pub last_freed_bytes: u64,
    pub last_trigger: Option<String>,
    /// Timestamp when automatic cleanup first observed this install (so a brand-new install waits
    /// `interval_days` unless free disk is below `low_disk_gb`).
    pub first_seen_at: Option<f64>,
}

impl Default for CleanupSettings {
    fn default() -> Self {
        Self {
            auto_enabled: true,
            interval_days: DEFAULT_INTERVAL_DAYS,
            low_disk_gb: DEFAULT_LOW_DISK_GB,
            last_run_at: None,
            last_freed_bytes: 0,
            last_trigger: None,
            first_seen_at: None,
        }
    }
}

/// One logged cleanup run written to `<work>/cleanup-log.jsonl`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct CleanupLogEntry {
    pub timestamp: f64,
    pub trigger: String,
    pub dry_run: bool,
    pub categories: Vec<String>,
    pub freed_bytes: u64,
    pub removed_count: usize,
    pub skipped_count: usize,
    pub errors: Vec<String>,
}

/// Request to preview or execute cleanup.
#[derive(Clone, Debug)]
pub(crate) struct CleanupRequest {
    pub dry_run: bool,
    pub include_safe: bool,
    pub opt_in: Vec<String>,
    pub approved_worktrees: Vec<String>,
    pub trigger: String,
}

/// Result of a cleanup preview or execution.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct CleanupResult {
    pub ok: bool,
    pub dry_run: bool,
    pub trigger: String,
    pub freed_bytes: u64,
    pub removed_count: usize,
    pub skipped_count: usize,
    pub categories: Vec<String>,
    pub removed: Vec<String>,
    pub skipped: Vec<String>,
    pub errors: Vec<String>,
}

fn now_unix() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn settings_from_value(v: Option<&Value>) -> CleanupSettings {
    let mut s = CleanupSettings::default();
    let Some(obj) = v.and_then(Value::as_object) else {
        return s;
    };
    if let Some(b) = obj.get("auto_enabled").and_then(Value::as_bool) {
        s.auto_enabled = b;
    }
    if let Some(d) = obj.get("interval_days").and_then(Value::as_u64) {
        s.interval_days = d.clamp(MIN_INTERVAL_DAYS, MAX_INTERVAL_DAYS);
    }
    if let Some(g) = obj.get("low_disk_gb").and_then(Value::as_f64)
        && g.is_finite()
    {
        s.low_disk_gb = g.clamp(MIN_LOW_DISK_GB, MAX_LOW_DISK_GB);
    }
    if let Some(t) = obj.get("last_run_at").and_then(Value::as_f64)
        && t.is_finite()
        && t > 0.0
    {
        s.last_run_at = Some(t);
    }
    if let Some(b) = obj.get("last_freed_bytes").and_then(Value::as_u64) {
        s.last_freed_bytes = b;
    }
    if let Some(tr) = obj.get("last_trigger").and_then(Value::as_str)
        && !tr.is_empty()
    {
        s.last_trigger = Some(tr.to_string());
    }
    if let Some(fs_at) = obj.get("first_seen_at").and_then(Value::as_f64)
        && fs_at.is_finite()
        && fs_at > 0.0
    {
        s.first_seen_at = Some(fs_at);
    }
    s
}

pub(crate) fn load_settings() -> CleanupSettings {
    paths::setting_with("cleanup", settings_from_value)
}

fn save_settings(s: &CleanupSettings) {
    let val = serde_json::to_value(s).unwrap_or_else(|_| json!({}));
    paths::update_config(|cfg| {
        cfg.insert("cleanup".into(), val);
    });
}

fn log_path_in(work: &Path) -> PathBuf {
    work.join(LOG_FILE)
}

pub(crate) fn append_log(work: &Path, entry: &CleanupLogEntry) {
    let path = log_path_in(work);
    let _ = fs::create_dir_all(work);
    if let Ok(line) = serde_json::to_string(entry)
        && let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&path)
    {
        let _ = writeln!(f, "{line}");
    }
}

pub(crate) fn read_recent_logs(work: &Path, limit: usize) -> Vec<CleanupLogEntry> {
    let Ok(raw) = fs::read_to_string(log_path_in(work)) else {
        return Vec::new();
    };
    let mut entries: Vec<CleanupLogEntry> = raw
        .lines()
        .filter_map(|l| serde_json::from_str::<CleanupLogEntry>(l).ok())
        .collect();
    entries.reverse();
    entries.truncate(limit);
    entries
}

/// Builds a live `CleanupEnv` and chat list from the running Fridae app and `chats.db`.
pub(crate) fn live_context(work_override: Option<&Path>) -> (CleanupEnv, Vec<ChatInfo>) {
    let home = paths::home_dir();
    let work = work_override
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PATHS.work.clone());
    let data_root = home.join("Documents").join(paths::DATA_DIR);
    let projects_dir = data_root.join("projects");
    let local_share_dir = env::var_os("XDG_DATA_HOME")
        .nonempty()
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local").join("share"));
    let cache_dir = env::var_os("XDG_CACHE_HOME")
        .nonempty()
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".cache"));
    let accounts_dir = if work_override.is_some() {
        local_share_dir.join(paths::DATA_DIR).join("accounts")
    } else {
        accounts::base()
    };
    let codemap_dir = local_share_dir.join(paths::DATA_DIR).join("codemap");
    let opt_dir = home.join(".local").join("opt");
    let chats_dir = work.join("chats");
    let chats_db_path = chats_dir.join(crate::chat_db::DB_FILE);

    let db = if work_override.is_some() {
        ChatDb::for_dir(&chats_dir)
    } else {
        ChatDb::shared()
    };

    let mut open_chat_ids: HashSet<String> = db.load_open_ids().into_iter().collect();
    let mut open_sessions: HashSet<String> = HashSet::new();
    let mut open_paths: Vec<PathBuf> = Vec::new();

    // Include live in-memory open chats (including closing/working chats).
    for snap in agents::open_chat_snapshots() {
        open_chat_ids.insert(snap.id.clone());
        if let Some(s) = snap.session {
            open_sessions.insert(s);
        }
        if let Some(tp) = snap.tree_path {
            open_paths.push(normalize(Path::new(&tp)));
        }
        if let Some(p) = snap.project {
            open_paths.push(normalize(Path::new(&p)));
        }
    }

    let records = db.all_chat_records();
    let mut chats = Vec::with_capacity(records.len());
    for rec in records {
        let is_open = open_chat_ids.contains(&rec.id);
        let tree_path = tree_path_from_json(rec.tree_json.as_deref());
        if is_open {
            if let Some(s) = &rec.session {
                open_sessions.insert(s.clone());
            }
            if let Some(tp) = &tree_path {
                open_paths.push(normalize(Path::new(tp)));
            }
            if let Some(p) = &rec.project {
                open_paths.push(normalize(Path::new(p)));
            }
        }
        chats.push(ChatInfo {
            id: rec.id,
            state: rec.state,
            open: is_open,
            session: rec.session,
            project: rec.project,
            tree_path,
        });
    }

    let (active_proc_strings, active_proc_paths) = safety::collect_active_processes();

    let env = CleanupEnv {
        home,
        work,
        projects_dir,
        accounts_dir,
        codemap_dir,
        cache_dir,
        local_share_dir,
        opt_dir,
        install_dir: PATHS.install.clone(),
        private_dir: paths::private_dir(),
        chats_db: chats_db_path,
        open_chat_ids,
        open_sessions,
        open_paths,
        active_proc_strings,
        active_proc_paths,
    };
    (env, chats)
}

/// Executes a cleanup request (or dry-run preview) against the given environment.
pub(crate) fn execute_with_env(
    env: &CleanupEnv,
    chats: &[ChatInfo],
    docker: &dyn DockerProbe,
    req: &CleanupRequest,
) -> CleanupResult {
    let report = scan_with_env(env, chats, docker);
    let newest_rb = newest_rollback_dir(&env.opt_dir);
    let rb = newest_rb.as_deref();

    let mut want_cats: HashSet<&str> = HashSet::new();
    if req.include_safe {
        want_cats.insert(CAT_CLI_LOGS);
        want_cats.insert(CAT_OLD_RELEASES);
        want_cats.insert(CAT_BUILD_CACHES);
    }
    for opt in &req.opt_in {
        want_cats.insert(opt.as_str());
    }
    let approved_wt: HashSet<String> = req.approved_worktrees.iter().cloned().collect();
    if !approved_wt.is_empty() {
        // Individually ticked warned worktrees are allowed even if the top category box isn't ticked.
        want_cats.insert(CAT_STALE_WORKTREES);
    }

    let mut freed_bytes = 0u64;
    let mut removed = Vec::new();
    let mut skipped = Vec::new();
    let mut errors = Vec::new();
    let mut ran_cats = Vec::new();

    // First, when running stale_worktrees for real on a live app, let the existing merged-worktree
    // sweeper cleanly release any clean merged managed worktrees it recognizes.
    for cat in &report.categories {
        if !want_cats.contains(cat.id.as_str()) {
            continue;
        }
        let cat_ticked = (cat.safe && req.include_safe)
            || req.opt_in.iter().any(|o| o == &cat.id);
        let mut cat_touched = false;

        for item in &cat.items {
            if cat.id == CAT_STALE_WORKTREES {
                if item.needs_individual_tick {
                    if !approved_wt.contains(&item.id) {
                        skipped.push(format!(
                            "{} (skipped: {})",
                            item.label,
                            item.warning
                                .as_deref()
                                .unwrap_or("requires individual confirmation")
                        ));
                        continue;
                    }
                } else if !cat_ticked && !approved_wt.contains(&item.id) {
                    continue;
                }
            } else if !cat_ticked {
                continue;
            }

            cat_touched = true;
            if req.dry_run {
                freed_bytes = freed_bytes.saturating_add(item.bytes);
                removed.push(item.id.clone());
                continue;
            }

            match item.kind {
                ItemKind::Path => {
                    let p = Path::new(&item.path);
                    match safe_remove_path(p, env, rb) {
                        Ok(()) => {
                            freed_bytes = freed_bytes.saturating_add(item.bytes);
                            removed.push(item.id.clone());
                        }
                        Err(e) => {
                            errors.push(format!("{}: {e}", item.label));
                        }
                    }
                }
                ItemKind::Worktree => {
                    let p = Path::new(&item.path);
                    match remove_worktree_item(p, item.needs_individual_tick, env, rb) {
                        Ok(()) => {
                            freed_bytes = freed_bytes.saturating_add(item.bytes);
                            removed.push(item.id.clone());
                        }
                        Err(e) => {
                            errors.push(format!("{}: {e}", item.label));
                        }
                    }
                }
                ItemKind::DockerImage => {
                    if cat.id != CAT_DOCKER_IMAGES {
                        continue;
                    }
                    match docker.remove_image(&item.id) {
                        Ok(()) => {
                            freed_bytes = freed_bytes.saturating_add(item.bytes);
                            removed.push(item.id.clone());
                        }
                        Err(e) => {
                            errors.push(format!("{}: {e}", item.label));
                        }
                    }
                }
            }
        }
        if cat_touched {
            ran_cats.push(cat.id.clone());
        }
    }

    let result = CleanupResult {
        ok: errors.is_empty(),
        dry_run: req.dry_run,
        trigger: req.trigger.clone(),
        freed_bytes,
        removed_count: removed.len(),
        skipped_count: skipped.len(),
        categories: ran_cats.clone(),
        removed,
        skipped,
        errors: errors.clone(),
    };

    if !req.dry_run {
        let entry = CleanupLogEntry {
            timestamp: now_unix(),
            trigger: req.trigger.clone(),
            dry_run: false,
            categories: ran_cats,
            freed_bytes,
            removed_count: result.removed_count,
            skipped_count: result.skipped_count,
            errors,
        };
        append_log(&env.work, &entry);
    }

    result
}

/// Removes a stale closed-chat worktree after re-checking every hard safety rule.
fn remove_worktree_item(
    path: &Path,
    force_approved: bool,
    env: &CleanupEnv,
    rb: Option<&Path>,
) -> Result<()> {
    let canon = check_deletable(path, env, rb)?;
    // If clean and unforced, double-check via `worktree_cleanup::is_clean_worktree`.
    if !force_approved && canon.join(".git").is_file() {
        let (dirty, unpushed, _) = scan::inspect_worktree_git(&canon);
        if dirty || unpushed > 0 {
            bail!("Worktree changed since scan (has uncommitted changes or unpushed commits)");
        }
    }
    // Find parent repo if this is a linked worktree, so Git unregisters it cleanly.
    let mut repo_top: Option<PathBuf> = None;
    if canon.join(".git").is_file() {
        let (ok, out) = projects::git_in(
            &canon,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        );
        if ok {
            let common = normalize(Path::new(out.lines().next().unwrap_or("").trim()));
            if common.name_text() == Some(".git") {
                repo_top = common.parent().map(Path::to_path_buf);
            }
        }
    }

    if let Some(ref top) = repo_top {
        let canon_str = canon.shown();
        let args: &[&str] = if force_approved {
            &["worktree", "remove", "--force", &canon_str]
        } else {
            &["worktree", "remove", &canon_str]
        };
        let (ok, _) = projects::git_in(top, args);
        if !ok && canon.exists() {
            safe_remove_path(&canon, env, rb)?;
        }
        let _ = projects::git_in(top, &["worktree", "prune"]);
    } else {
        safe_remove_path(&canon, env, rb)?;
    }

    // Clear stale worktree pointers in ChatDb for any saved chat pointing at this path.
    let chats_dir = env.work.join("chats");
    if chats_dir.join(crate::chat_db::DB_FILE).is_file() {
        let db = ChatDb::for_dir(&chats_dir);
        for rec in db.tree_records() {
            if let Some(tp) = tree_path_from_json(rec.tree_json.as_deref())
                && normalize(Path::new(&tp)) == canon
            {
                let _ = db.clear_tree_pointer(
                    &rec.id,
                    rec.tree_json.as_deref().unwrap_or_default(),
                    crate::pulls::on(),
                );
            }
        }
    }
    Ok(())
}

/// Evaluates whether the automatic SAFE-only scheduler should trigger right now.
pub(crate) fn auto_trigger_due(
    settings: &CleanupSettings,
    now: f64,
    free_bytes: u64,
) -> Option<&'static str> {
    if !settings.auto_enabled {
        return None;
    }
    let threshold_bytes = (settings.low_disk_gb * GB_BYTES).max(0.0) as u64;
    if free_bytes > 0 && free_bytes < threshold_bytes {
        let cooled = settings
            .last_run_at
            .is_none_or(|t| now - t >= LOW_DISK_COOLDOWN_SECS);
        if cooled {
            return Some("low_disk");
        }
    }
    let interval_secs = (settings.interval_days.max(MIN_INTERVAL_DAYS) as f64) * 86_400.0;
    let baseline = settings.last_run_at.or(settings.first_seen_at)?;
    if now - baseline >= interval_secs {
        return Some("scheduled");
    }
    None
}

/// Runs one automatic SAFE-only cleanup pass if due, updating settings and logging the run.
pub(crate) fn check_auto_once() -> Option<CleanupResult> {
    if cfg!(test) || env::var("FRIDAE_DISABLE_AUTO_CLEANUP").ok().as_deref() == Some("1") {
        return None;
    }
    let _guard = lock(&RUN_LOCK);
    let mut settings = load_settings();
    let now = now_unix();
    if settings.first_seen_at.is_none() {
        settings.first_seen_at = Some(now);
        save_settings(&settings);
    }
    let disk = scan::disk_space(&PATHS.work);
    let trigger = auto_trigger_due(&settings, now, disk.free_bytes)?;

    // Also let the existing merged-worktree sweeper tidy clean merged worktrees alongside safe cleanup.
    let _ = crate::worktree_cleanup::sweep_merged();

    let (env, chats) = live_context(None);
    let req = CleanupRequest {
        dry_run: false,
        include_safe: true,
        opt_in: Vec::new(), // NEVER auto-delete opt-in categories!
        approved_worktrees: Vec::new(),
        trigger: trigger.into(),
    };
    let res = execute_with_env(&env, &chats, &SystemDocker, &req);
    settings.last_run_at = Some(now_unix());
    settings.last_freed_bytes = res.freed_bytes;
    settings.last_trigger = Some(trigger.into());
    save_settings(&settings);
    eprintln!(
        "[cleanup] auto ({trigger}): freed {} bytes across {} item(s)",
        res.freed_bytes, res.removed_count
    );
    Some(res)
}

/// Wakes the background cleanup scheduler (e.g. after settings change).
pub(crate) fn wake() {
    let (mutex, cv) = &WAKE;
    let mut n = lock(mutex);
    *n = n.wrapping_add(1);
    cv.notify_all();
}

/// Starts the background automatic safe-cleanup watcher once on app startup.
pub(crate) fn start_watcher() {
    if cfg!(test) || STARTED.replace(true) {
        return;
    }
    thread::spawn(|| {
        let (mutex, cv) = &WAKE;
        let mut seen = *lock(mutex);
        let mut wait = secs(INITIAL_DELAY_SECS);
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
                let remain = deadline.saturating_duration_since(now).min(secs(2));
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
            let _ = check_auto_once();
            let check_secs = env::var("FRIDAE_CLEANUP_CHECK_SECS")
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
                .filter(|&n| n >= 10)
                .unwrap_or(SCHEDULER_CHECK_SECS);
            wait = secs(check_secs);
        }
    });
}

// ------------------------------------------------------------ HTTP API handlers

/// Free and total space where Fridae keeps its work, without a scan.
pub(crate) fn disk_of_work() -> Value { json!(scan::disk_space(&PATHS.work)) }

/// `GET /api/cleanup/scan` — read-only dry-run scan + settings + recent logs.
pub(crate) fn api_scan() -> Value {
    let (env, chats) = live_context(None);
    let report = scan_with_env(&env, &chats, &SystemDocker);
    let settings = load_settings();
    let recent_logs = read_recent_logs(&env.work, MAX_RECENT_LOGS);
    json!({
        "ok": true,
        "dry_run": true,
        "scanned_at": report.scanned_at,
        "disk": report.disk,
        "safe_total_bytes": report.safe_total_bytes,
        "opt_in_total_bytes": report.opt_in_total_bytes,
        "categories": report.categories,
        "settings": settings,
        "recent_logs": recent_logs,
    })
}

/// `POST /api/cleanup/run` — preview (`dry_run: true`) or execute cleanup.
pub(crate) fn api_run(body: &Value) -> Value {
    let dry_run = body.get("dry_run").and_then(Value::as_bool).unwrap_or(true)
        || body.str("confirm") != Some("cleanup");
    let include_safe = body
        .get("include_safe")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let opt_in: Vec<String> = body
        .items("opt_in")
        .filter_map(Value::as_str)
        .map(ToString::to_string)
        .collect();
    let approved_worktrees: Vec<String> = body
        .items("approved_worktrees")
        .filter_map(Value::as_str)
        .map(ToString::to_string)
        .collect();

    let _guard = lock(&RUN_LOCK);
    let (env, chats) = live_context(None);
    let req = CleanupRequest {
        dry_run,
        include_safe,
        opt_in,
        approved_worktrees,
        trigger: "manual".into(),
    };
    let result = execute_with_env(&env, &chats, &SystemDocker, &req);
    if !dry_run {
        let mut settings = load_settings();
        settings.last_run_at = Some(now_unix());
        settings.last_freed_bytes = result.freed_bytes;
        settings.last_trigger = Some("manual".into());
        save_settings(&settings);
    }
    serde_json::to_value(result).unwrap_or_else(|e| err_json(format!("Serialize failed: {e}")))
}

/// `POST /api/cleanup/settings` — update automatic cleanup schedule and low-disk threshold.
pub(crate) fn api_settings(body: &Value) -> Value {
    let mut settings = load_settings();
    if let Some(b) = body.get("auto_enabled").and_then(Value::as_bool) {
        settings.auto_enabled = b;
    }
    if let Some(v) = body.get("interval_days") {
        let Some(days) = v
            .as_u64()
            .filter(|&d| (MIN_INTERVAL_DAYS..=MAX_INTERVAL_DAYS).contains(&d))
        else {
            return err_json(format!(
                "Cleanup interval must be between {MIN_INTERVAL_DAYS} and {MAX_INTERVAL_DAYS} days."
            ));
        };
        settings.interval_days = days;
    }
    if let Some(v) = body.get("low_disk_gb") {
        let Some(gb) = v
            .as_f64()
            .filter(|g| g.is_finite() && (MIN_LOW_DISK_GB..=MAX_LOW_DISK_GB).contains(g))
        else {
            return err_json(format!(
                "Low-disk threshold must be between {MIN_LOW_DISK_GB:.0} and {MAX_LOW_DISK_GB:.0} GB."
            ));
        };
        settings.low_disk_gb = (gb * 10.0).round() / 10.0;
    }
    if settings.first_seen_at.is_none() {
        settings.first_seen_at = Some(now_unix());
    }
    save_settings(&settings);
    wake();
    json!({"ok": true, "settings": settings})
}

/// Standalone read-only dry-run CLI command (`fridae --cleanup-dry-run`).
/// Never deletes anything, never acquires the single-instance app lock.
pub(crate) fn cli_dry_run(args: &[String]) -> i32 {
    let json_only = args.iter().any(|a| a == "--json");
    let home = paths::home_dir();
    let default_work = env::var("RBXKIT_WORK")
        .ok()
        .nonempty()
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join("Documents").join(paths::DATA_DIR).join("work"));
    let (env, chats) = live_context(Some(&default_work));
    let report: ScanReport = scan_with_env(&env, &chats, &SystemDocker);
    if json_only {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into())
        );
        return 0;
    }
    println!(
        "Fridae Cleanup Dry Run (read-only — nothing deleted)\nFree disk: {:.2} GiB / {:.2} GiB ({})",
        report.disk.free_bytes as f64 / 1_073_741_824.0,
        report.disk.total_bytes as f64 / 1_073_741_824.0,
        report.disk.mount
    );
    println!(
        "Safe total: {:.2} MiB | Opt-in total: {:.2} MiB\n",
        report.safe_total_bytes as f64 / 1_048_576.0,
        report.opt_in_total_bytes as f64 / 1_048_576.0
    );
    for c in &report.categories {
        let kind = if c.safe { "SAFE" } else { "OPT-IN" };
        println!(
            "[{kind}] {}: {:.2} MiB ({} items, {} skipped){}",
            c.title,
            c.bytes as f64 / 1_048_576.0,
            c.item_count,
            c.skipped_count,
            c.note
                .as_deref()
                .map(|n| format!(" — {n}"))
                .unwrap_or_default()
        );
        for it in c.items.iter().take(12) {
            let warn = it
                .warning
                .as_deref()
                .map(|w| format!(" [WARN: {w}]"))
                .unwrap_or_default();
            println!(
                "    - {} ({:.2} MiB){warn}",
                it.label,
                it.bytes as f64 / 1_048_576.0
            );
        }
        if c.items.len() > 12 {
            println!("    ... and {} more", c.items.len() - 12);
        }
    }
    0
}
