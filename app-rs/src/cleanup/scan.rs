//! Read-only dry-run scanner for Fridae's safe and opt-in cleanup categories.

use std::io::{BufRead, BufReader};

use serde::{Deserialize, Serialize};

use crate::prelude::*;
use super::safety::{
    self, CleanupEnv, check_deletable, contains_audio, is_in_use_by_process, is_open_chat_path,
    is_protected_music_path, newest_rollback_dir, normalize,
};

pub(crate) const CAT_CLI_LOGS: &str = "cli_logs";
pub(crate) const CAT_OLD_RELEASES: &str = "old_releases";
pub(crate) const CAT_BUILD_CACHES: &str = "build_caches";
pub(crate) const CAT_TURNS_CLOSED: &str = "turns_closed";
pub(crate) const CAT_STALE_WORKTREES: &str = "stale_worktrees";
pub(crate) const CAT_OLD_WEIGHTS: &str = "old_weights";
pub(crate) const CAT_DOCKER_IMAGES: &str = "docker_images";

/// Minimal chat snapshot needed by the scanner (detached from SQLite/agents for pure unit testing).
#[derive(Clone, Debug)]
pub(crate) struct ChatInfo {
    pub id: String,
    pub state: String,
    pub open: bool,
    pub session: Option<String>,
    pub project: Option<String>,
    pub tree_path: Option<String>,
}

/// Free/total disk stats for the filesystem holding Fridae's work folder.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct DiskInfo {
    pub free_bytes: u64,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub mount: String,
}

/// Kind of cleanup target so execution uses the right removal mechanism.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ItemKind {
    Path,
    Worktree,
    DockerImage,
}

/// One discovered leftover item (always read-only during scan).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct CleanupItem {
    /// Stable identifier (canonical path or Docker image ID).
    pub id: String,
    pub label: String,
    pub detail: String,
    pub path: String,
    pub bytes: u64,
    pub kind: ItemKind,
    pub dirty: bool,
    pub unpushed_commits: usize,
    pub needs_individual_tick: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

/// One category row shown on the Cleanup screen.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct CategoryReport {
    pub id: String,
    pub title: String,
    pub desc: String,
    pub safe: bool,
    pub available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub bytes: u64,
    /// Bytes selectable by the category checkbox alone (excludes warned worktrees that need individual ticks).
    pub default_bytes: u64,
    pub item_count: usize,
    pub skipped_count: usize,
    pub items: Vec<CleanupItem>,
}

/// Complete read-only scan snapshot.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct ScanReport {
    pub dry_run: bool,
    pub scanned_at: f64,
    pub disk: DiskInfo,
    pub safe_total_bytes: u64,
    pub opt_in_total_bytes: u64,
    pub categories: Vec<CategoryReport>,
}

/// Abstraction for querying & removing unused Docker images (mockable in tests).
pub(crate) trait DockerProbe {
    fn list_unused(&self) -> Result<Vec<DockerImageInfo>, String>;
    fn remove_image(&self, id: &str) -> Result<(), String>;
}

#[derive(Clone, Debug)]
pub(crate) struct DockerImageInfo {
    pub id: String,
    pub label: String,
    pub bytes: u64,
}

pub(crate) struct SystemDocker;

impl DockerProbe for SystemDocker {
    fn list_unused(&self) -> Result<Vec<DockerImageInfo>, String> {
        if paths::which("docker").is_none() {
            return Err("Docker is not installed.".into());
        }
        // 1. Collect exact image IDs used by EVERY container (running or stopped).
        let mut ps = Command::new("docker");
        ps.args(["ps", "-a", "-q"]).captured();
        paths::quiet(&mut ps);
        let ps_out = ps
            .run_output()
            .map_err(|e| format!("Docker unavailable: {e}"))?;
        if !ps_out.status.success() {
            let err = String::from_utf8_lossy(&ps_out.stderr).trim().to_string();
            return Err(if err.is_empty() {
                "Docker daemon is not running.".into()
            } else {
                format!("Docker unavailable: {err}")
            });
        }
        let cids: Vec<String> = String::from_utf8_lossy(&ps_out.stdout)
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect();
        let mut used_ids: HashSet<String> = HashSet::new();
        if !cids.is_empty() {
            let mut insp = Command::new("docker");
            insp.arg("inspect")
                .args(["--format", "{{.Image}}"])
                .args(&cids)
                .captured();
            paths::quiet(&mut insp);
            if let Ok(out) = insp.run_output()
                && out.status.success()
            {
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    let id = line.trim();
                    if !id.is_empty() {
                        used_ids.insert(id.to_string());
                    }
                }
            }
        }
        // 2. List all local images with full IDs.
        let mut imgs = Command::new("docker");
        imgs.args([
            "images",
            "--no-trunc",
            "--format",
            "{{.ID}}\t{{.Repository}}:{{.Tag}}",
        ])
        .captured();
        paths::quiet(&mut imgs);
        let img_out = imgs
            .run_output()
            .map_err(|e| format!("Could not list Docker images: {e}"))?;
        if !img_out.status.success() {
            return Err(String::from_utf8_lossy(&img_out.stderr).trim().to_string());
        }
        let mut candidates: Vec<(String, String)> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for line in String::from_utf8_lossy(&img_out.stdout).lines() {
            let Some((id, repo_tag)) = line.split_once('\t') else {
                continue;
            };
            let id = id.trim();
            if id.is_empty() || used_ids.contains(id) || !seen.insert(id.to_string()) {
                continue;
            }
            candidates.push((id.to_string(), repo_tag.trim().to_string()));
        }
        if candidates.is_empty() {
            return Ok(Vec::new());
        }
        // 3. Query exact byte sizes via `docker image inspect`.
        let mut size_cmd = Command::new("docker");
        size_cmd
            .args(["image", "inspect", "--format", "{{.Id}}\t{{.Size}}"])
            .args(candidates.iter().map(|(id, _)| id.as_str()))
            .captured();
        paths::quiet(&mut size_cmd);
        let mut sizes: HashMap<String, u64> = HashMap::new();
        if let Ok(out) = size_cmd.run_output()
            && out.status.success()
        {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                if let Some((id, sz)) = line.split_once('\t')
                    && let Ok(bytes) = sz.trim().parse::<u64>()
                {
                    sizes.insert(id.trim().to_string(), bytes);
                }
            }
        }
        let mut out: Vec<DockerImageInfo> = candidates
            .into_iter()
            .map(|(id, label)| {
                let bytes = sizes.get(&id).copied().unwrap_or(0);
                let short = id.strip_prefix("sha256:").unwrap_or(&id);
                let short = &short[..short.len().min(12)];
                let nice = if label == "<none>:<none>" {
                    format!("untagged ({short})")
                } else {
                    format!("{label} ({short})")
                };
                DockerImageInfo {
                    id,
                    label: nice,
                    bytes,
                }
            })
            .collect();
        out.sort_by(|a, b| b.bytes.cmp(&a.bytes));
        Ok(out)
    }

    fn remove_image(&self, id: &str) -> Result<(), String> {
        let mut cmd = Command::new("docker");
        cmd.args(["image", "rm", id]).captured();
        paths::quiet(&mut cmd);
        let out = cmd
            .run_output()
            .map_err(|e| format!("Could not run docker image rm: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    }
}

/// Computes filesystem free/total space for `path`.
#[cfg(unix)]
pub(crate) fn disk_space(path: &Path) -> DiskInfo {
    use std::ffi::CString;
    let probe = if path.exists() {
        path
    } else {
        path.parent().unwrap_or_else(|| Path::new("/"))
    };
    let Ok(cpath) = CString::new(probe.to_string_lossy().as_bytes()) else {
        return DiskInfo::default();
    };
    let mut st: libc::statvfs = unsafe { mem::zeroed() };
    let rc = unsafe { libc::statvfs(cpath.as_ptr(), &mut st) };
    if rc != 0 {
        return DiskInfo::default();
    }
    let frsize = st.f_frsize as u64;
    let total = (st.f_blocks as u64).saturating_mul(frsize);
    let free = (st.f_bavail as u64).saturating_mul(frsize);
    let used = total.saturating_sub((st.f_bfree as u64).saturating_mul(frsize));
    DiskInfo {
        free_bytes: free,
        total_bytes: total,
        used_bytes: used,
        mount: probe.shown(),
    }
}

#[cfg(windows)]
pub(crate) fn disk_space(path: &Path) -> DiskInfo {
    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            dir: *const u16,
            avail: *mut u64,
            total: *mut u64,
            free: *mut u64,
        ) -> i32;
    }
    let probe = if path.exists() {
        path
    } else {
        path.parent().unwrap_or(path)
    };
    let wide: Vec<u16> = probe.as_os_str().to_string_lossy().encode_utf16().chain([0]).collect();
    let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut total, &mut free) };
    if ok == 0 {
        return DiskInfo::default();
    }
    DiskInfo {
        free_bytes: avail,
        total_bytes: total,
        used_bytes: total.saturating_sub(free),
        mount: probe.shown(),
    }
}

/// Computes total file size of `path` without ever following symlinks.
pub(crate) fn path_size_no_symlinks(path: &Path) -> u64 {
    fn walk(p: &Path, depth: usize) -> u64 {
        if depth > 48 {
            return 0;
        }
        let Ok(meta) = fs::symlink_metadata(p) else {
            return 0;
        };
        if meta.file_type().is_symlink() {
            return 0;
        }
        if meta.is_file() {
            return meta.len();
        }
        if !meta.is_dir() {
            return 0;
        }
        let mut total = 0u64;
        let Ok(entries) = fs::read_dir(p) else {
            return 0;
        };
        for entry in entries.flatten() {
            total = total.saturating_add(walk(&entry.path(), depth + 1));
        }
        total
    }
    walk(path, 0)
}

/// Runs a full read-only dry-run scan across all safe and opt-in categories.
pub(crate) fn scan_with_env(
    env: &CleanupEnv,
    chats: &[ChatInfo],
    docker: &dyn DockerProbe,
) -> ScanReport {
    let newest_rb = newest_rollback_dir(&env.opt_dir);
    let rb = newest_rb.as_deref();

    let safe_cats = vec![
        scan_cli_logs(env, chats, rb),
        scan_old_releases(env, rb),
        scan_build_caches(env, rb),
    ];
    let opt_cats = vec![
        scan_turns_closed(env, chats, rb),
        scan_stale_worktrees(env, chats, rb),
        scan_old_weights(env, rb),
        scan_docker_images(docker),
    ];

    let safe_total_bytes = safe_cats.iter().map(|c| c.bytes).sum();
    let opt_in_total_bytes = opt_cats.iter().map(|c| c.bytes).sum();

    let mut categories = safe_cats;
    categories.extend(opt_cats);

    ScanReport {
        dry_run: true,
        scanned_at: now_unix(),
        disk: disk_space(&env.work),
        safe_total_bytes,
        opt_in_total_bytes,
        categories,
    }
}

fn now_unix() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn short_path(path: &Path, env: &CleanupEnv) -> String {
    if let Ok(rel) = path.strip_prefix(&env.home) {
        return format!("~/{}", rel.shown());
    }
    path.shown()
}

fn push_checked_path(
    items: &mut Vec<CleanupItem>,
    skipped: &mut usize,
    path: &Path,
    label: String,
    detail: String,
    env: &CleanupEnv,
    rb: Option<&Path>,
) {
    match check_deletable(path, env, rb) {
        Ok(canon) => {
            let bytes = path_size_no_symlinks(&canon);
            if bytes == 0 && !canon.is_dir() {
                return;
            }
            items.push(CleanupItem {
                id: canon.shown(),
                label,
                detail,
                path: canon.shown(),
                bytes,
                kind: ItemKind::Path,
                dirty: false,
                unpushed_commits: 0,
                needs_individual_tick: false,
                warning: None,
            });
        }
        Err(_) => {
            *skipped += 1;
        }
    }
}

/// Reads the first JSON line (`session_meta`) from a Codex rollout file.
fn codex_session_meta(path: &Path) -> Option<(Option<String>, Option<String>)> {
    if path.extension().and_then(|e| e.to_str()) == Some("zst") {
        let f = fs::File::open(path).ok()?;
        let dec = ruzstd::decoding::StreamingDecoder::new(f).ok()?;
        let mut reader = BufReader::new(dec);
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let v: Value = parse_json(&line)?;
        if v["type"] != "session_meta" {
            return None;
        }
        return Some((v["payload"].owned("id"), v["payload"].owned("cwd")));
    }
    let f = fs::File::open(path).ok()?;
    let mut reader = BufReader::new(f);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let v: Value = parse_json(&line)?;
    if v["type"] != "session_meta" {
        return None;
    }
    Some((v["payload"].owned("id"), v["payload"].owned("cwd")))
}

fn scan_cli_logs(env: &CleanupEnv, chats: &[ChatInfo], rb: Option<&Path>) -> CategoryReport {
    let mut items = Vec::new();
    let mut skipped = 0usize;

    // Build closed vs open session and dedicated worktree cwd sets.
    let mut open_sessions = env.open_sessions.clone();
    let mut open_cwds: HashSet<PathBuf> = env.open_paths.iter().map(|p| normalize(p)).collect();
    for c in chats.iter().filter(|c| c.open || env.open_chat_ids.contains(&c.id)) {
        if let Some(s) = &c.session {
            open_sessions.insert(s.clone());
        }
        if let Some(tp) = &c.tree_path {
            open_cwds.insert(normalize(Path::new(tp)));
        }
        if let Some(p) = &c.project {
            open_cwds.insert(normalize(Path::new(p)));
        }
    }

    let trees_root = normalize(&env.work.join("trees"));
    let mut closed_sessions: HashSet<String> = HashSet::new();
    let mut closed_tree_cwds: HashSet<PathBuf> = HashSet::new();
    for c in chats {
        if c.open || env.open_chat_ids.contains(&c.id) {
            continue;
        }
        // Only settled/closed active chats (not deleted/moved which remain judgement calls).
        if c.state != "active" {
            continue;
        }
        if let Some(s) = &c.session
            && !open_sessions.contains(s)
        {
            closed_sessions.insert(s.clone());
        }
        if let Some(tp) = &c.tree_path {
            let n = normalize(Path::new(tp));
            if n.starts_with(&trees_root) && !open_cwds.contains(&n) {
                closed_tree_cwds.insert(n);
            }
        }
    }

    // 1. Codex / ChatGPT rollout logs under ~/.codex and accounts/chatgpt-*
    let mut codex_roots = vec![env.home.join(".codex")];
    if let Ok(entries) = fs::read_dir(&env.accounts_dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with("chatgpt") && e.path().is_dir() {
                codex_roots.push(e.path());
            }
        }
    }
    for root in codex_roots {
        for sub in ["sessions", "archived_sessions"] {
            let base = root.join(sub);
            if !base.is_dir() {
                continue;
            }
            walk_files(&base, 6, &mut |file| {
                let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if !name.starts_with("rollout-")
                    || !(name.ends_with(".jsonl") || name.ends_with(".jsonl.zst"))
                {
                    return;
                }
                let Some((sess_id, cwd)) = codex_session_meta(file) else {
                    return;
                };
                if let Some(ref sid) = sess_id
                    && open_sessions.contains(sid)
                {
                    skipped += 1;
                    return;
                }
                let cwd_norm = cwd.as_deref().map(|s| normalize(Path::new(s)));
                if let Some(ref cn) = cwd_norm
                    && (open_cwds.contains(cn)
                        || is_in_use_by_process(cn, env)
                        || env.open_paths.iter().any(|op| {
                            let opn = normalize(op);
                            opn.starts_with(&trees_root) && (cn == &opn || cn.starts_with(&opn))
                        }))
                {
                    skipped += 1;
                    return;
                }
                let matches_closed_session =
                    sess_id.as_ref().is_some_and(|s| closed_sessions.contains(s));
                let matches_closed_tree = cwd_norm.as_ref().is_some_and(|cn| {
                    closed_tree_cwds
                        .iter()
                        .any(|ct| cn == ct || cn.starts_with(ct))
                });
                if !matches_closed_session && !matches_closed_tree {
                    return;
                }
                push_checked_path(
                    &mut items,
                    &mut skipped,
                    file,
                    name.to_string(),
                    format!("Codex log · {}", short_path(file, env)),
                    env,
                    rb,
                );
            });
        }
    }

    // 2. Claude project session logs under ~/.claude/projects and accounts/claude-*/projects
    let mut claude_proj_roots = vec![env.home.join(".claude").join("projects")];
    if let Ok(entries) = fs::read_dir(&env.accounts_dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with("claude") && e.path().is_dir() {
                claude_proj_roots.push(e.path().join("projects"));
                claude_proj_roots.push(e.path().join(".claude").join("projects"));
            }
        }
    }
    let mut seen_claude = HashSet::new();
    for proot in claude_proj_roots {
        if !proot.is_dir() || !seen_claude.insert(normalize(&proot)) {
            continue;
        }
        for proj_entry in fs::read_dir(&proot).into_iter().flatten().flatten() {
            let pdir = proj_entry.path();
            if !pdir.is_dir() {
                continue;
            }
            for item_entry in fs::read_dir(&pdir).into_iter().flatten().flatten() {
                let ip = item_entry.path();
                let Ok(meta) = fs::symlink_metadata(&ip) else {
                    continue;
                };
                if meta.file_type().is_symlink() {
                    continue;
                }
                if meta.is_file() && ip.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                    let stem = ip
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("")
                        .to_string();
                    if open_sessions.contains(&stem) {
                        skipped += 1;
                        continue;
                    }
                    if !closed_sessions.contains(&stem) {
                        continue;
                    }
                    push_checked_path(
                        &mut items,
                        &mut skipped,
                        &ip,
                        format!("{stem}.jsonl"),
                        format!("Claude log · {}", short_path(&ip, env)),
                        env,
                        rb,
                    );
                    let sibling_dir = pdir.join(&stem);
                    if sibling_dir.is_dir() {
                        push_checked_path(
                            &mut items,
                            &mut skipped,
                            &sibling_dir,
                            format!("{stem}/"),
                            format!("Claude tool results · {}", short_path(&sibling_dir, env)),
                            env,
                            rb,
                        );
                    }
                }
            }
        }
    }

    // 3. Trashed Claude skills/plugins (.trash)
    let mut trash_dirs = vec![
        env.home.join(".claude").join("skills").join(".trash"),
        env.home.join(".claude").join("plugins").join(".trash"),
    ];
    if let Ok(entries) = fs::read_dir(&env.accounts_dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                trash_dirs.push(p.join("skills").join(".trash"));
                trash_dirs.push(p.join("plugins").join(".trash"));
                trash_dirs.push(p.join(".claude").join("skills").join(".trash"));
                trash_dirs.push(p.join(".claude").join("plugins").join(".trash"));
            }
        }
    }
    for td in trash_dirs {
        if td.is_dir() {
            push_checked_path(
                &mut items,
                &mut skipped,
                &td,
                short_path(&td, env),
                "Trashed Claude skill/plugin copies".into(),
                env,
                rb,
            );
        }
    }

    // 4. Incomplete uv `.tmp*` downloads in account caches and root uv cache
    let mut uv_roots = vec![env.cache_dir.join("uv")];
    if let Ok(entries) = fs::read_dir(&env.accounts_dir) {
        for e in entries.flatten() {
            let p = e.path().join(".cache").join("uv");
            if p.is_dir() {
                uv_roots.push(p);
            }
        }
    }
    for uvr in uv_roots {
        for e in fs::read_dir(&uvr).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with(".tmp") {
                push_checked_path(
                    &mut items,
                    &mut skipped,
                    &e.path(),
                    name,
                    format!("Incomplete uv download · {}", short_path(&e.path(), env)),
                    env,
                    rb,
                );
            }
        }
    }

    // 5. Old cursor-agent versions (keep active symlinked target and newest version)
    let cursor_versions = env.local_share_dir.join("cursor-agent").join("versions");
    if cursor_versions.is_dir() {
        let active_target = fs::canonicalize(env.home.join(".local/bin/cursor-agent")).ok();
        let mut vers: Vec<(SystemTime, String, PathBuf)> = Vec::new();
        for e in fs::read_dir(&cursor_versions).into_iter().flatten().flatten() {
            let p = e.path();
            if let Ok(m) = fs::symlink_metadata(&p)
                && !m.file_type().is_symlink()
                && m.is_dir()
            {
                let name = e.file_name().to_string_lossy().into_owned();
                vers.push((m.modified().unwrap_or(UNIX_EPOCH), name, p));
            }
        }
        vers.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        // Always keep the newest version.
        let newest = vers.last().map(|(_, _, p)| normalize(p));
        for (_, name, p) in vers {
            let n = normalize(&p);
            if newest.as_ref() == Some(&n)
                || active_target
                    .as_ref()
                    .is_some_and(|at| at.starts_with(&n))
            {
                continue;
            }
            push_checked_path(
                &mut items,
                &mut skipped,
                &p,
                format!("cursor-agent {name}"),
                format!("Old CLI version · {}", short_path(&p, env)),
                env,
                rb,
            );
        }
    }

    dedup_and_sort(&mut items);
    let bytes: u64 = items.iter().map(|i| i.bytes).sum();
    CategoryReport {
        id: CAT_CLI_LOGS.into(),
        title: "CLI session logs".into(),
        desc: "Raw Codex and Claude logs from closed chats, trashed CLI caches, and partial downloads. Transcripts stay in chats.db.".into(),
        safe: true,
        available: true,
        note: None,
        bytes,
        default_bytes: bytes,
        item_count: items.len(),
        skipped_count: skipped,
        items,
    }
}

fn scan_old_releases(env: &CleanupEnv, rb: Option<&Path>) -> CategoryReport {
    let mut items = Vec::new();
    let mut skipped = 0usize;

    // 1. projects/fridae/release-*
    let fridae_proj = env.projects_dir.join("fridae");
    for e in fs::read_dir(&fridae_proj).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("release-") {
            push_checked_path(
                &mut items,
                &mut skipped,
                &e.path(),
                name,
                format!("Old release folder · {}", short_path(&e.path(), env)),
                env,
                rb,
            );
        }
    }

    // 2. .cache/fridae-doing/release-* and .cache/fridae-doing/deploy*
    let doing = env.cache_dir.join("fridae-doing");
    for e in fs::read_dir(&doing).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let p = e.path();
        if !p.is_dir() {
            continue;
        }
        if name.starts_with("release-") || name == "deploy" || name.starts_with("deploy-") {
            push_checked_path(
                &mut items,
                &mut skipped,
                &p,
                name.clone(),
                format!("Old deploy/release copy · {}", short_path(&p, env)),
                env,
                rb,
            );
        }
    }

    // 3. ~/.local/opt/fridae.bak-* (newest rollback is automatically skipped by check_deletable)
    for e in fs::read_dir(&env.opt_dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("fridae.bak-") && e.path().is_dir() {
            push_checked_path(
                &mut items,
                &mut skipped,
                &e.path(),
                name,
                format!("Older rollback backup · {}", short_path(&e.path(), env)),
                env,
                rb,
            );
        }
    }

    dedup_and_sort(&mut items);
    let bytes: u64 = items.iter().map(|i| i.bytes).sum();
    CategoryReport {
        id: CAT_OLD_RELEASES.into(),
        title: "Old releases & deploy copies".into(),
        desc: "Old packaged release folders and past deploy copies. Keeps the live install, newest rollback, and any staged switch.".into(),
        safe: true,
        available: true,
        note: None,
        bytes,
        default_bytes: bytes,
        item_count: items.len(),
        skipped_count: skipped,
        items,
    }
}

fn scan_build_caches(env: &CleanupEnv, rb: Option<&Path>) -> CategoryReport {
    let mut items = Vec::new();
    let mut skipped = 0usize;

    // 1. Cargo targets: projects/fridae/race/targets/*, .cache/fridae-doing/target, .cache/fridae-xcheck
    let race_targets = env.projects_dir.join("fridae").join("race").join("targets");
    for e in fs::read_dir(&race_targets).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        push_checked_path(
            &mut items,
            &mut skipped,
            &e.path(),
            format!("race/targets/{name}"),
            format!("Cargo target cache · {}", short_path(&e.path(), env)),
            env,
            rb,
        );
    }

    for (path, label, desc) in [
        (
            env.cache_dir.join("fridae-doing").join("target"),
            "fridae-doing/target",
            "Cargo build cache",
        ),
        (
            env.cache_dir.join("fridae-xcheck"),
            "fridae-xcheck",
            "Cross-check build cache",
        ),
        (
            env.local_share_dir.join("pnpm").join("store"),
            "pnpm store",
            "pnpm package cache",
        ),
        (
            env.cache_dir.join("ms-playwright"),
            "Playwright browsers",
            "Playwright browser cache",
        ),
    ] {
        if path.exists() {
            push_checked_path(
                &mut items,
                &mut skipped,
                &path,
                label.into(),
                format!("{desc} · {}", short_path(&path, env)),
                env,
                rb,
            );
        }
    }

    // 2. Codemap cache (per-project folder so any active codemap build is skipped individually)
    for e in fs::read_dir(&env.codemap_dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        push_checked_path(
            &mut items,
            &mut skipped,
            &e.path(),
            format!("codemap/{name}"),
            format!("Codemap cache · {}", short_path(&e.path(), env)),
            env,
            rb,
        );
    }

    // 3. uv caches (~/.cache/uv and accounts/*/.cache/uv), per entry so active MCP envs are spared
    let mut uv_roots = vec![("uv".to_string(), env.cache_dir.join("uv"))];
    if let Ok(entries) = fs::read_dir(&env.accounts_dir) {
        for e in entries.flatten() {
            let uv = e.path().join(".cache").join("uv");
            if uv.is_dir() {
                let acct = e.file_name().to_string_lossy().into_owned();
                uv_roots.push((format!("{acct} uv"), uv));
            }
        }
    }
    for (tag, uvr) in uv_roots {
        if !uvr.is_dir() {
            continue;
        }
        for e in fs::read_dir(&uvr).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with(".tmp") {
                continue; // Already counted in cli_logs safe-now
            }
            if name == "archive-v0" && e.path().is_dir() {
                for ae in fs::read_dir(e.path()).into_iter().flatten().flatten() {
                    let aname = ae.file_name().to_string_lossy().into_owned();
                    push_checked_path(
                        &mut items,
                        &mut skipped,
                        &ae.path(),
                        format!("{tag}/archive-v0/{aname}"),
                        format!("uv archive cache · {}", short_path(&ae.path(), env)),
                        env,
                        rb,
                    );
                }
            } else {
                push_checked_path(
                    &mut items,
                    &mut skipped,
                    &e.path(),
                    format!("{tag}/{name}"),
                    format!("uv cache · {}", short_path(&e.path(), env)),
                    env,
                    rb,
                );
            }
        }
    }

    dedup_and_sort(&mut items);
    let bytes: u64 = items.iter().map(|i| i.bytes).sum();
    CategoryReport {
        id: CAT_BUILD_CACHES.into(),
        title: "Build & tool caches".into(),
        desc: "Cargo targets, codemap cache, and uv/pnpm/Playwright caches. Rebuilt or re-downloaded on demand; active processes are skipped.".into(),
        safe: true,
        available: true,
        note: None,
        bytes,
        default_bytes: bytes,
        item_count: items.len(),
        skipped_count: skipped,
        items,
    }
}

fn safe_chat_id(chat: &str) -> String {
    chat.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(64)
        .collect()
}

/// True if bare turns repo `repo` holds refs for any open chat ID.
fn turns_repo_has_open_chat(repo: &Path, open_safe_ids: &HashSet<String>) -> bool {
    if open_safe_ids.is_empty() {
        return false;
    }
    let refs_dir = repo.join("refs").join("fridae");
    if let Ok(entries) = fs::read_dir(&refs_dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if open_safe_ids.contains(&name) {
                return true;
            }
        }
    }
    if let Ok(packed) = fs::read_to_string(repo.join("packed-refs")) {
        for line in packed.lines() {
            if let Some((_, r)) = line.split_once(" refs/fridae/")
                && let Some(cid) = r.split('/').next()
                && open_safe_ids.contains(cid)
            {
                return true;
            }
        }
    }
    false
}

fn scan_turns_closed(env: &CleanupEnv, chats: &[ChatInfo], rb: Option<&Path>) -> CategoryReport {
    let mut items = Vec::new();
    let mut skipped = 0usize;

    let turns_root = env.work.join("turns");
    if !turns_root.is_dir() {
        return empty_opt_category(
            CAT_TURNS_CLOSED,
            "Undo history for closed chats",
            "Per-turn diff snapshots (work/turns) for closed or removed chats. Open chats are always kept.",
        );
    }

    let mut open_safe_ids: HashSet<String> = env
        .open_chat_ids
        .iter()
        .map(|id| safe_chat_id(id))
        .collect();
    let mut protected_turn_repos: HashSet<PathBuf> = HashSet::new();
    for c in chats.iter().filter(|c| c.open || env.open_chat_ids.contains(&c.id)) {
        open_safe_ids.insert(safe_chat_id(&c.id));
        if let Some(p) = &c.project {
            protected_turn_repos.insert(normalize(&crate::turns::repo_for(
                &turns_root,
                Path::new(p),
            )));
        }
        if let Some(tp) = &c.tree_path {
            protected_turn_repos.insert(normalize(&crate::turns::repo_for(
                &turns_root,
                Path::new(tp),
            )));
        }
    }
    for op in &env.open_paths {
        protected_turn_repos.insert(normalize(&crate::turns::repo_for(&turns_root, op)));
    }

    for e in fs::read_dir(&turns_root).into_iter().flatten().flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".git") || !p.is_dir() {
            continue;
        }
        let norm = normalize(&p);
        if protected_turn_repos.contains(&norm) || turns_repo_has_open_chat(&norm, &open_safe_ids) {
            skipped += 1;
            continue;
        }
        push_checked_path(
            &mut items,
            &mut skipped,
            &p,
            name,
            format!("Undo snapshot repo · {}", short_path(&p, env)),
            env,
            rb,
        );
    }

    dedup_and_sort(&mut items);
    let bytes: u64 = items.iter().map(|i| i.bytes).sum();
    CategoryReport {
        id: CAT_TURNS_CLOSED.into(),
        title: "Undo history for closed chats".into(),
        desc: "Per-turn diff snapshots (work/turns) for closed or removed chats. Open chats are always kept.".into(),
        safe: false,
        available: true,
        note: None,
        bytes,
        default_bytes: bytes,
        item_count: items.len(),
        skipped_count: skipped,
        items,
    }
}

/// Checks git working tree dirtiness and unpushed commits for a worktree (including nested `fridae/` repo if present).
pub(crate) fn inspect_worktree_git(wt: &Path) -> (bool, usize, Option<String>) {
    let mut dirty = false;
    let mut unpushed = 0usize;

    let mut repos = vec![wt.to_path_buf()];
    // If the worktree wraps a nested git checkout (e.g. `<wt>/fridae/.git`), inspect that too!
    for sub in ["fridae"] {
        let nested = wt.join(sub);
        if nested.join(".git").exists() {
            repos.push(nested);
        }
    }

    for repo in repos {
        if !repo.join(".git").exists() {
            continue;
        }
        // Check uncommitted / untracked changes (excluding Fridae's own `.agents/` metadata dir).
        let (ok_st, out_st) = projects::git_in(
            &repo,
            &["status", "--porcelain=v1", "--untracked-files=normal"],
        );
        if !ok_st {
            dirty = true;
        } else {
            for line in out_st.lines() {
                let path_part = line.get(3..).unwrap_or("").trim();
                if path_part.is_empty()
                    || path_part == ".agents/"
                    || path_part.starts_with(".agents/")
                {
                    continue;
                }
                dirty = true;
                break;
            }
        }

        // Check unpushed commits unique to this worktree's HEAD (not already pushed to any remote
        // and not already merged into local main/master, which remain in the main repository).
        let current_branch = projects::git_in(&repo, &["symbolic-ref", "--short", "-q", "HEAD"])
            .1
            .trim()
            .to_string();
        let (ok_rem, out_rem) = projects::git_in(&repo, &["remote"]);
        let has_remote = ok_rem && !out_rem.trim().is_empty();
        let mut excl: Vec<String> = Vec::new();
        if has_remote {
            excl.push("--remotes".into());
        }
        for base in ["main", "master"] {
            if current_branch == base {
                continue;
            }
            let r = format!("refs/heads/{base}");
            if projects::git_in(&repo, &["rev-parse", "--verify", "--quiet", &r]).0 {
                excl.push(r);
            }
        }
        if !excl.is_empty() {
            let mut args: Vec<&str> = vec!["rev-list", "--count", "HEAD", "--not"];
            args.extend(excl.iter().map(String::as_str));
            let (ok_up, out_up) = projects::git_in(&repo, &args);
            if ok_up {
                unpushed = unpushed.saturating_add(out_up.trim().parse::<usize>().unwrap_or(0));
            }
        }
    }

    let warning = match (dirty, unpushed) {
        (true, n) if n > 0 => Some(format!(
            "Uncommitted changes · {n} unpushed {}",
            if n == 1 { "commit" } else { "commits" }
        )),
        (true, _) => Some("Uncommitted changes".into()),
        (false, n) if n > 0 => Some(format!(
            "{n} unpushed {}",
            if n == 1 { "commit" } else { "commits" }
        )),
        _ => None,
    };
    (dirty, unpushed, warning)
}

fn scan_stale_worktrees(env: &CleanupEnv, chats: &[ChatInfo], rb: Option<&Path>) -> CategoryReport {
    let mut items = Vec::new();
    let mut skipped = 0usize;

    let mut open_trees: HashSet<PathBuf> = env.open_paths.iter().map(|p| normalize(p)).collect();
    for c in chats.iter().filter(|c| c.open || env.open_chat_ids.contains(&c.id)) {
        if let Some(tp) = &c.tree_path {
            open_trees.insert(normalize(Path::new(tp)));
        }
    }

    let mut candidates: Vec<(String, PathBuf)> = Vec::new();
    // 1. Managed worktrees: work/trees/<repo_key>/<leaf>
    let trees_root = env.work.join("trees");
    for repo_entry in fs::read_dir(&trees_root).into_iter().flatten().flatten() {
        let rpath = repo_entry.path();
        let Ok(rmeta) = fs::symlink_metadata(&rpath) else {
            continue;
        };
        if rmeta.file_type().is_symlink() || !rmeta.is_dir() {
            continue;
        }
        let repo_name = repo_entry.file_name().to_string_lossy().into_owned();
        if is_protected_music_path(&rpath, env) || is_open_chat_path(&rpath, env) {
            skipped += 1;
            continue;
        }
        // Check if this directory is itself a direct worktree (e.g. legacy `work/trees/i-need-you-to-clean-music-3a8c1e` or `data-cleaning-9b8546`).
        if rpath.join(".git").exists() {
            candidates.push((repo_name, rpath));
            continue;
        }
        for leaf_entry in fs::read_dir(&rpath).into_iter().flatten().flatten() {
            let lpath = leaf_entry.path();
            let Ok(lmeta) = fs::symlink_metadata(&lpath) else {
                continue;
            };
            if lmeta.file_type().is_symlink() || !lmeta.is_dir() {
                continue;
            }
            let leaf_name = leaf_entry.file_name().to_string_lossy().into_owned();
            candidates.push((format!("{repo_name}/{leaf_name}"), lpath));
        }
    }

    // 2. Legacy worktrees: work/wt-*
    for entry in fs::read_dir(&env.work).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let p = entry.path();
        if name.starts_with("wt-") && p.is_dir() {
            candidates.push((name, p));
        }
    }

    for (label, path) in candidates {
        let norm = normalize(&path);
        if open_trees.iter().any(|ot| norm == *ot || ot.starts_with(&norm) || norm.starts_with(ot)) {
            skipped += 1;
            continue;
        }
        if is_protected_music_path(&path, env)
            || is_in_use_by_process(&path, env)
            || contains_audio(&path)
        {
            skipped += 1;
            continue;
        }
        let Ok(canon) = check_deletable(&path, env, rb) else {
            skipped += 1;
            continue;
        };
        let bytes = path_size_no_symlinks(&canon);
        let (dirty, unpushed, warning) = inspect_worktree_git(&canon);
        let needs_tick = dirty || unpushed > 0;
        items.push(CleanupItem {
            id: canon.shown(),
            label,
            detail: short_path(&canon, env),
            path: canon.shown(),
            bytes,
            kind: ItemKind::Worktree,
            dirty,
            unpushed_commits: unpushed,
            needs_individual_tick: needs_tick,
            warning,
        });
    }

    dedup_and_sort(&mut items);
    let bytes: u64 = items.iter().map(|i| i.bytes).sum();
    let default_bytes: u64 = items
        .iter()
        .filter(|i| !i.needs_individual_tick)
        .map(|i| i.bytes)
        .sum();
    CategoryReport {
        id: CAT_STALE_WORKTREES.into(),
        title: "Stale worktrees of closed chats".into(),
        desc: "Git worktrees in work/trees from closed chats. Worktrees with uncommitted changes or unpushed commits are skipped unless ticked one by one.".into(),
        safe: false,
        available: true,
        note: None,
        bytes,
        default_bytes,
        item_count: items.len(),
        skipped_count: skipped,
        items,
    }
}

fn scan_old_weights(env: &CleanupEnv, rb: Option<&Path>) -> CategoryReport {
    let mut items = Vec::new();
    let mut skipped = 0usize;

    let roots = [
        (env.cache_dir.join("olos-review").join("w"), "olos-review weights"),
        (env.local_share_dir.join("olos").join("weights"), "olos weights"),
    ];
    for (dir, group_label) in roots {
        if !dir.is_dir() {
            continue;
        }
        // If any process uses the directory, skip.
        if is_in_use_by_process(&dir, env) {
            skipped += 1;
            continue;
        }
        for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            push_checked_path(
                &mut items,
                &mut skipped,
                &p,
                name,
                format!("{group_label} · {}", short_path(&p, env)),
                env,
                rb,
            );
        }
    }

    dedup_and_sort(&mut items);
    let bytes: u64 = items.iter().map(|i| i.bytes).sum();
    CategoryReport {
        id: CAT_OLD_WEIGHTS.into(),
        title: "Old trained model weights".into(),
        desc: "Cached or local trained model checkpoints (safetensors / weights). Verify you have another copy before removing.".into(),
        safe: false,
        available: true,
        note: None,
        bytes,
        default_bytes: bytes,
        item_count: items.len(),
        skipped_count: skipped,
        items,
    }
}

fn scan_docker_images(docker: &dyn DockerProbe) -> CategoryReport {
    match docker.list_unused() {
        Ok(imgs) => {
            let items: Vec<CleanupItem> = imgs
                .into_iter()
                .map(|img| CleanupItem {
                    id: img.id.clone(),
                    label: img.label,
                    detail: img.id.clone(),
                    path: img.id,
                    bytes: img.bytes,
                    kind: ItemKind::DockerImage,
                    dirty: false,
                    unpushed_commits: 0,
                    needs_individual_tick: false,
                    warning: None,
                })
                .collect();
            let bytes: u64 = items.iter().map(|i| i.bytes).sum();
            CategoryReport {
                id: CAT_DOCKER_IMAGES.into(),
                title: "Unused Docker images".into(),
                desc: "Docker images not used by any running or stopped container.".into(),
                safe: false,
                available: true,
                note: None,
                bytes,
                default_bytes: bytes,
                item_count: items.len(),
                skipped_count: 0,
                items,
            }
        }
        Err(reason) => CategoryReport {
            id: CAT_DOCKER_IMAGES.into(),
            title: "Unused Docker images".into(),
            desc: "Docker images not used by any running or stopped container.".into(),
            safe: false,
            available: false,
            note: Some(reason),
            bytes: 0,
            default_bytes: 0,
            item_count: 0,
            skipped_count: 0,
            items: Vec::new(),
        },
    }
}

fn empty_opt_category(id: &str, title: &str, desc: &str) -> CategoryReport {
    CategoryReport {
        id: id.into(),
        title: title.into(),
        desc: desc.into(),
        safe: false,
        available: true,
        note: None,
        bytes: 0,
        default_bytes: 0,
        item_count: 0,
        skipped_count: 0,
        items: Vec::new(),
    }
}

fn walk_files(dir: &Path, max_depth: usize, f: &mut impl FnMut(&Path)) {
    fn inner(dir: &Path, depth: usize, max_depth: usize, f: &mut impl FnMut(&Path)) {
        if depth > max_depth {
            return;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                inner(&p, depth + 1, max_depth, f);
            } else if meta.is_file() {
                f(&p);
            }
        }
    }
    inner(dir, 0, max_depth, f);
}

fn dedup_and_sort(items: &mut Vec<CleanupItem>) {
    let mut seen = HashSet::new();
    items.retain(|i| seen.insert(i.id.clone()));
    items.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.label.cmp(&b.label)));
}

/// Helper to extract tree path from a chat record's `tree_json` without relying on `PATHS.work`.
pub(crate) fn tree_path_from_json(tree_json: Option<&str>) -> Option<String> {
    let v = tree_json.and_then(parse_json)?;
    v.str("path")
        .or_else(|| v.str("folder"))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}
