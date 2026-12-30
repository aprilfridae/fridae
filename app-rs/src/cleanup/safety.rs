//! Hard safety rules enforced in code before any scan result is offered or any path is deleted.
//!
//! Every rule here is defense-in-depth: both the scanner and the deleter call [`check_deletable`].

use std::path::Component;

use crate::prelude::*;

/// Audio file extensions that are strictly protected everywhere.
pub(crate) const AUDIO_EXTS: &[&str] = &[
    "wav", "mp3", "flac", "aif", "aiff", "ogg", "m4a", "opus", "aac", "wma", "alac", "mka", "caf",
    "labx", "mid", "midi",
];

/// Path components/substrings that identify protected music or audio folders.
const PROTECTED_MUSIC_PATTERNS: &[&str] = &[
    "i-need-you-to-clean-music",
    "tempmediastorage",
];

/// Everything the safety layer needs to know about the host environment.
/// Injectable in tests so unit tests never touch the real home directory.
#[derive(Clone, Debug)]
pub(crate) struct CleanupEnv {
    pub home: PathBuf,
    pub work: PathBuf,
    pub projects_dir: PathBuf,
    pub accounts_dir: PathBuf,
    pub codemap_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub local_share_dir: PathBuf,
    pub opt_dir: PathBuf,
    pub install_dir: PathBuf,
    pub private_dir: PathBuf,
    pub chats_db: PathBuf,
    /// Open or running chat IDs (from live agents + `open_chats` table).
    pub open_chat_ids: HashSet<String>,
    /// CLI session IDs belonging to open or running chats.
    pub open_sessions: HashSet<String>,
    /// Canonicalized paths (project dirs, worktrees) belonging to open or running chats.
    pub open_paths: Vec<PathBuf>,
    /// Paths and command lines currently referenced by running processes (excluding this PID).
    pub active_proc_strings: Vec<String>,
    /// Canonicalized paths currently held open by running processes (cwd, open fds, mapped files).
    pub active_proc_paths: Vec<PathBuf>,
}

impl CleanupEnv {
    /// Allowed root directories under which Cleanup is permitted to delete entries.
    /// Anything whose resolved canonical path does not sit strictly inside one of these roots is refused.
    pub(crate) fn allowed_roots(&self) -> Vec<PathBuf> {
        let mut roots = vec![
            self.home.join(".codex").join("sessions"),
            self.home.join(".codex").join("archived_sessions"),
            self.home.join(".claude").join("projects"),
            self.home.join(".claude").join("skills").join(".trash"),
            self.home.join(".claude").join("plugins").join(".trash"),
            self.local_share_dir.join("cursor-agent").join("versions"),
            self.accounts_dir.clone(),
            self.codemap_dir.clone(),
            self.work.join("turns"),
            self.work.join("trees"),
            self.projects_dir.join("fridae"),
            self.cache_dir.join("fridae-doing"),
            self.cache_dir.join("fridae-xcheck"),
            self.cache_dir.join("uv"),
            self.cache_dir.join("ms-playwright"),
            self.cache_dir.join("olos-review").join("w"),
            self.local_share_dir.join("pnpm").join("store"),
            self.local_share_dir.join("olos").join("weights"),
            self.opt_dir.clone(),
        ];
        // Also allow legacy `work/wt-*` siblings directly under `work` (validated more narrowly by prefix).
        roots.push(self.work.clone());
        roots
    }

    /// Music roots that are unconditionally protected.
    pub(crate) fn music_roots(&self) -> Vec<PathBuf> {
        vec![self.home.join("music"), self.home.join("Music")]
    }
}

/// Normalize a path without requiring it to exist; canonicalizes when possible.
pub(crate) fn normalize(path: &Path) -> PathBuf {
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

/// True if `path` has a protected audio file extension.
pub(crate) fn is_audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            let low = ext.to_ascii_lowercase();
            AUDIO_EXTS.contains(&low.as_str())
        })
}

/// True if `path` matches `~/music`, `~/Music`, music-job trees, or Gemini `.tempmediaStorage`.
pub(crate) fn is_protected_music_path(path: &Path, env: &CleanupEnv) -> bool {
    let norm = normalize(path);
    for m in env.music_roots() {
        let mn = normalize(&m);
        if norm == mn || norm.starts_with(&mn) || path == m || path.starts_with(&m) {
            return true;
        }
    }
    for p in [path, norm.as_path()] {
        let low = p.to_string_lossy().to_ascii_lowercase();
        if PROTECTED_MUSIC_PATTERNS.iter().any(|pat| low.contains(pat)) {
            return true;
        }
        // Check individual components for `.tempmediaStorage` or exact `music` under home.
        for c in p.components() {
            if let Component::Normal(os) = c {
                let name = os.to_string_lossy().to_ascii_lowercase();
                if name.contains("tempmediastorage") || name.contains("i-need-you-to-clean-music") {
                    return true;
                }
            }
        }
    }
    if is_audio_file(path) || is_audio_file(&norm) {
        return true;
    }
    false
}

/// Recursively checks whether a directory contains ANY audio file anywhere inside.
/// Never follows symlinks. Returns `true` (conservatively protecting the folder) if an audio file is found.
pub(crate) fn contains_audio(path: &Path) -> bool {
    fn walk(dir: &Path, depth: usize) -> bool {
        if depth > 48 {
            return false;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            return false;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                // Never follow symlinks; still check if the link name itself looks like audio.
                if is_audio_file(&p) {
                    return true;
                }
                continue;
            }
            if meta.is_file() {
                if is_audio_file(&p) {
                    return true;
                }
            } else if meta.is_dir() && walk(&p, depth + 1) {
                return true;
            }
        }
        false
    }
    if is_audio_file(path) {
        return true;
    }
    match fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => false,
        Ok(m) if m.is_dir() => walk(path, 0),
        _ => false,
    }
}

/// True if `path` is or overlaps core Fridae data that must NEVER be deleted.
pub(crate) fn is_protected_core_path(path: &Path, env: &CleanupEnv) -> bool {
    let norm = normalize(path);
    let protected_exact_or_ancestors = [
        env.chats_db.clone(),
        env.work.join("chats"),
        env.work.join("attachments"),
        env.work.join("chat-images"),
        env.work.join("chat-index"),
        env.work.join("usage.jsonl"),
        env.private_dir.clone(),
        env.install_dir.clone(),
        env.opt_dir.join("fridae"),
        env.home.join("Documents").join(paths::DATA_DIR).join("shared.env"),
        env.home.join("fridae-tools").join("swap-headless.log"),
    ];
    for p in protected_exact_or_ancestors {
        let pn = normalize(&p);
        if norm == pn || norm.starts_with(&pn) || pn.starts_with(&norm) {
            return true;
        }
    }
    // Protect critical files anywhere inside accounts or config.
    if let Some(name) = norm.file_name().and_then(|n| n.to_str()) {
        let low = name.to_ascii_lowercase();
        if matches!(
            low.as_str(),
            "chats.db"
                | "chats.db-wal"
                | "chats.db-shm"
                | "config.json"
                | "shared.env"
                | "thread_history_1.sqlite"
                | "logs_2.sqlite"
        ) {
            return true;
        }
    }
    false
}

/// Finds the newest rollback directory `~/.local/opt/fridae.bak-*` (if any) so it is always protected.
pub(crate) fn newest_rollback_dir(opt_dir: &Path) -> Option<PathBuf> {
    let mut baks: Vec<(SystemTime, String, PathBuf)> = Vec::new();
    for entry in fs::read_dir(opt_dir).into_iter().flatten().flatten() {
        let p = entry.path();
        let Ok(meta) = fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("fridae.bak-") {
            continue;
        }
        let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
        baks.push((mtime, name, normalize(&p)));
    }
    baks.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    baks.pop().map(|(_, _, p)| p)
}

/// True if `path` is the live install, the newest rollback copy, or anything needed by a staged/tonight server switch.
pub(crate) fn is_protected_switch_or_rollback(
    path: &Path,
    env: &CleanupEnv,
    newest_rollback: Option<&Path>,
) -> bool {
    let norm = normalize(path);
    let live_opt = normalize(&env.opt_dir.join("fridae"));
    if norm == live_opt || norm.starts_with(&live_opt) || live_opt.starts_with(&norm) {
        return true;
    }
    let install_n = normalize(&env.install_dir);
    if !install_n.as_os_str().is_empty()
        && (norm == install_n || norm.starts_with(&install_n) || install_n.starts_with(&norm))
    {
        return true;
    }
    if let Some(nr) = newest_rollback {
        let nr_n = normalize(nr);
        if norm == nr_n || norm.starts_with(&nr_n) || nr_n.starts_with(&norm) {
            return true;
        }
    }
    // Never delete `fridae-before-jobs-*` config backups automatically/in safe mode.
    if let Some(parent) = norm.parent()
        && normalize(parent) == normalize(&env.opt_dir)
        && let Some(name) = norm.file_name().and_then(|n| n.to_str())
        && (name == "fridae" || name.starts_with("fridae-before-jobs"))
    {
        return true;
    }
    // Protect tonight's server switch and any active/staged deploy folder under `.cache/fridae-doing`.
    let doing = normalize(&env.cache_dir.join("fridae-doing"));
    if norm == doing {
        return true;
    }
    if let Ok(rel) = norm.strip_prefix(&doing) {
        if let Some(Component::Normal(first)) = rel.components().next() {
            let top_name = first.to_string_lossy();
            let top_dir = doing.join(first);
            if top_name.starts_with("deploy-tonight") {
                return true;
            }
            if top_name == "deploy" && top_dir.join("logs").join("deploy.lock").exists() {
                return true;
            }
            if top_name.starts_with("deploy") {
                // Any deploy folder holding a staged fallback package (`stage/`) or live watcher scripts is protected.
                if top_dir.join("stage").is_dir()
                    || top_dir.join("watch.sh").is_file()
                    || top_dir.join("disk.sh").is_file()
                    || top_dir.join("logs").join("deploy.lock").exists()
                {
                    return true;
                }
            }
        }
    }
    false
}

/// True if `path` overlaps any open/running chat's worktree or project folder (when deleting a worktree/turn/log).
pub(crate) fn is_open_chat_path(path: &Path, env: &CleanupEnv) -> bool {
    let norm = normalize(path);
    for op in &env.open_paths {
        let opn = normalize(op);
        if norm == opn || opn.starts_with(&norm) {
            return true;
        }
        // Only treat `norm.starts_with(&opn)` as open if `opn` is itself a worktree (not a shared parent like `projects/fridae`).
        let trees_root = normalize(&env.work.join("trees"));
        if opn.starts_with(&trees_root) && norm.starts_with(&opn) {
            return true;
        }
    }
    false
}

/// True if any running process (other than our own) currently references `path`.
pub(crate) fn is_in_use_by_process(path: &Path, env: &CleanupEnv) -> bool {
    let norm = normalize(path);
    let raw_s = path.to_string_lossy();
    let norm_s = norm.to_string_lossy();
    for pp in &env.active_proc_paths {
        if pp == &norm || pp.starts_with(&norm) {
            return true;
        }
    }
    // Check command-line references (avoid matching very short paths).
    if norm_s.len() >= 10 {
        for cmd in &env.active_proc_strings {
            if cmd.contains(norm_s.as_ref()) || (!raw_s.is_empty() && cmd.contains(raw_s.as_ref())) {
                return true;
            }
        }
    }
    false
}

/// Verifies `path` is strictly inside one of the known Fridae cleanup roots,
/// resolves symlinks, and refuses any symlink or path escaping outside allowed roots.
pub(crate) fn verify_inside_allowed_root(path: &Path, env: &CleanupEnv) -> Result<PathBuf> {
    if !path.is_absolute() {
        bail!("Cleanup path must be absolute: {}", path.display());
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        bail!("Cleanup path may not contain '..': {}", path.display());
    }
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("Cannot inspect {}: {e}", path.display()))?;
    if meta.file_type().is_symlink() {
        bail!(
            "Refusing to follow or delete symlink: {}",
            path.display()
        );
    }
    let canon = fs::canonicalize(path)
        .map_err(|e| format!("Cannot resolve {}: {e}", path.display()))?;

    // Check that no ancestor between the allowed root and `path` is a symlink escaping outside.
    let work_canon = normalize(&env.work);
    let projects_fridae = normalize(&env.projects_dir.join("fridae"));
    let opt_canon = normalize(&env.opt_dir);
    let accounts_canon = normalize(&env.accounts_dir);

    for root in env.allowed_roots() {
        let root_canon = normalize(&root);
        if canon == root_canon {
            // Never delete a top-level allowed root itself (except specific leaf cache dirs like ms-playwright / pnpm/store / target / fridae-xcheck / .trash / weights).
            let leaf_ok = matches!(
                root_canon.file_name().and_then(|n| n.to_str()),
                Some("ms-playwright" | "fridae-xcheck" | "store" | ".trash" | "w" | "weights")
            );
            if leaf_ok {
                return Ok(canon);
            }
            continue;
        }
        if !canon.starts_with(&root_canon) {
            continue;
        }
        // Narrow checks for broader roots so Cleanup can NEVER delete arbitrary files in `work/`, `projects/fridae/`, `accounts/`, or `.local/opt/`.
        if root_canon == work_canon {
            // Under `work/`, only `work/turns/*.git`, `work/trees/*/*`, and legacy `work/wt-*` are allowed.
            let Ok(rel) = canon.strip_prefix(&work_canon) else {
                continue;
            };
            let first = rel
                .components()
                .next()
                .and_then(|c| match c {
                    Component::Normal(s) => s.to_str(),
                    _ => None,
                })
                .unwrap_or("");
            if first == "turns" || first == "trees" || first.starts_with("wt-") {
                return Ok(canon);
            }
            continue;
        }
        if root_canon == projects_fridae {
            // Under `projects/fridae/`, ONLY `release-*` and `race/targets/*` are allowed!
            let Ok(rel) = canon.strip_prefix(&projects_fridae) else {
                continue;
            };
            let comps: Vec<&str> = rel
                .components()
                .filter_map(|c| match c {
                    Component::Normal(s) => s.to_str(),
                    _ => None,
                })
                .collect();
            if comps.first().is_some_and(|s| s.starts_with("release-"))
                || (comps.len() >= 3 && comps[0] == "race" && comps[1] == "targets")
            {
                return Ok(canon);
            }
            continue;
        }
        if root_canon == opt_canon {
            // Under `.local/opt/`, ONLY `fridae.bak-*` rollback directories are allowed!
            let Ok(rel) = canon.strip_prefix(&opt_canon) else {
                continue;
            };
            let first = rel
                .components()
                .next()
                .and_then(|c| match c {
                    Component::Normal(s) => s.to_str(),
                    _ => None,
                })
                .unwrap_or("");
            if first.starts_with("fridae.bak-") {
                return Ok(canon);
            }
            continue;
        }
        if root_canon == accounts_canon {
            // Under `accounts/<acct>/`, ONLY `sessions`, `archived_sessions`, `projects`, `.cache/uv`, and `.trash` are allowed!
            let Ok(rel) = canon.strip_prefix(&accounts_canon) else {
                continue;
            };
            let comps: Vec<&str> = rel
                .components()
                .filter_map(|c| match c {
                    Component::Normal(s) => s.to_str(),
                    _ => None,
                })
                .collect();
            if comps.len() >= 2
                && (matches!(comps[1], "sessions" | "archived_sessions" | "projects")
                    || (comps.len() >= 3 && comps[1] == ".cache" && comps[2] == "uv")
                    || (comps.len() >= 3
                        && matches!(comps[1], "skills" | "plugins")
                        && comps[2] == ".trash")
                    || (comps.len() >= 4
                        && comps[1] == ".claude"
                        && matches!(comps[2], "skills" | "plugins")
                        && comps[3] == ".trash"))
            {
                return Ok(canon);
            }
            continue;
        }
        return Ok(canon);
    }

    bail!(
        "Path is outside known Fridae cleanup roots: {}",
        canon.display()
    )
}

/// Master safety gate: returns `Ok(canonical_path)` iff `path` satisfies EVERY hard rule.
pub(crate) fn check_deletable(
    path: &Path,
    env: &CleanupEnv,
    newest_rollback: Option<&Path>,
) -> Result<PathBuf> {
    if is_protected_music_path(path, env) {
        bail!("Protected music or audio path: {}", path.display());
    }
    let canon = verify_inside_allowed_root(path, env)?;
    if is_protected_music_path(&canon, env) {
        bail!("Protected music or audio path: {}", canon.display());
    }
    if is_protected_core_path(&canon, env) {
        bail!("Protected Fridae core data: {}", canon.display());
    }
    if is_protected_switch_or_rollback(&canon, env, newest_rollback) {
        bail!(
            "Protected live install, newest rollback, or active deploy: {}",
            canon.display()
        );
    }
    if is_open_chat_path(&canon, env) {
        bail!("In use by an open or running chat: {}", canon.display());
    }
    if is_in_use_by_process(&canon, env) {
        bail!("In use by a running process: {}", canon.display());
    }
    if contains_audio(&canon) {
        bail!(
            "Folder contains audio files and is protected: {}",
            canon.display()
        );
    }
    Ok(canon)
}

/// Safely removes a file or directory after re-verifying every hard rule.
/// Never follows symlinks inside the directory tree.
pub(crate) fn safe_remove_path(
    path: &Path,
    env: &CleanupEnv,
    newest_rollback: Option<&Path>,
) -> Result<()> {
    let canon = check_deletable(path, env, newest_rollback)?;
    let meta = fs::symlink_metadata(&canon)
        .map_err(|e| format!("Cannot stat {}: {e}", canon.display()))?;
    if meta.file_type().is_symlink() {
        bail!("Refusing to delete symlink: {}", canon.display());
    }
    if meta.is_file() {
        fs::remove_file(&canon)
            .map_err(|e| format!("Could not remove {}: {e}", canon.display()))?;
        return Ok(());
    }
    if meta.is_dir() {
        remove_dir_no_follow(&canon)?;
        return Ok(());
    }
    bail!("Unsupported file type: {}", canon.display())
}

/// Recursively deletes a directory without ever following symlinks.
/// Any symlink inside is unlinked itself (never traversed into its target).
fn remove_dir_no_follow(dir: &Path) -> Result<()> {
    for entry in fs::read_dir(dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| format!("entry in {}: {e}", dir.display()))?;
        let p = entry.path();
        let meta = fs::symlink_metadata(&p)
            .map_err(|e| format!("lstat {}: {e}", p.display()))?;
        if meta.file_type().is_symlink() || meta.is_file() {
            fs::remove_file(&p).map_err(|e| format!("unlink {}: {e}", p.display()))?;
        } else if meta.is_dir() {
            remove_dir_no_follow(&p)?;
        } else {
            let _ = fs::remove_file(&p);
        }
    }
    fs::remove_dir(dir).map_err(|e| format!("rmdir {}: {e}", dir.display()))
}

/// Collects running process paths and command lines on Linux via `/proc` (excluding our own PID).
#[cfg(target_os = "linux")]
pub(crate) fn collect_active_processes() -> (Vec<String>, Vec<PathBuf>) {
    let my_pid = std::process::id();
    let mut cmds = Vec::new();
    let mut paths = Vec::new();
    let Ok(proc_dir) = fs::read_dir("/proc") else {
        return (cmds, paths);
    };
    for entry in proc_dir.flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        if pid == my_pid {
            continue;
        }
        let pdir = entry.path();
        if let Ok(raw) = fs::read(pdir.join("cmdline")) {
            let s = String::from_utf8_lossy(&raw).replace('\0', " ");
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                cmds.push(trimmed.to_string());
            }
        }
        if let Ok(cwd) = fs::read_link(pdir.join("cwd")) {
            paths.push(normalize(&cwd));
        }
        if let Ok(exe) = fs::read_link(pdir.join("exe")) {
            paths.push(normalize(&exe));
        }
        if let Ok(fds) = fs::read_dir(pdir.join("fd")) {
            for fd in fds.flatten().take(128) {
                if let Ok(target) = fs::read_link(fd.path())
                    && target.is_absolute()
                {
                    let s = target.to_string_lossy();
                    if !s.starts_with("/dev/") && !s.starts_with("/proc/") && !s.starts_with("/sys/")
                    {
                        paths.push(normalize(&target));
                    }
                }
            }
        }
    }
    (cmds, paths)
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn collect_active_processes() -> (Vec<String>, Vec<PathBuf>) {
    (Vec::new(), Vec::new())
}
