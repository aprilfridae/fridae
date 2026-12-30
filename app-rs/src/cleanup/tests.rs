use super::safety::{
    CleanupEnv, check_deletable, contains_audio, is_audio_file, newest_rollback_dir, normalize,
    safe_remove_path,
};
use super::scan::{
    CAT_BUILD_CACHES, CAT_CLI_LOGS, CAT_DOCKER_IMAGES, CAT_OLD_RELEASES, CAT_OLD_WEIGHTS,
    CAT_STALE_WORKTREES, CAT_TURNS_CLOSED, ChatInfo, DockerImageInfo, DockerProbe, scan_with_env,
};
use super::{
    CleanupRequest, CleanupSettings, auto_trigger_due, execute_with_env, read_recent_logs,
};
use crate::prelude::*;

struct MockDocker {
    images: Mutex<Vec<DockerImageInfo>>,
    removed: Mutex<Vec<String>>,
    unavailable: Option<String>,
}

impl MockDocker {
    fn with(images: Vec<DockerImageInfo>) -> Self {
        Self {
            images: Mutex::new(images),
            removed: Mutex::new(Vec::new()),
            unavailable: None,
        }
    }
    fn absent() -> Self {
        Self {
            images: Mutex::new(Vec::new()),
            removed: Mutex::new(Vec::new()),
            unavailable: Some("Docker is not installed.".into()),
        }
    }
}

impl DockerProbe for MockDocker {
    fn list_unused(&self) -> Result<Vec<DockerImageInfo>, String> {
        if let Some(ref msg) = self.unavailable {
            return Err(msg.clone());
        }
        Ok(lock(&self.images).clone())
    }
    fn remove_image(&self, id: &str) -> Result<(), String> {
        lock(&self.removed).push(id.to_string());
        lock(&self.images).retain(|i| i.id != id);
        Ok(())
    }
}

fn fixture(name: &str) -> (PathBuf, CleanupEnv) {
    let root = paths::test_dir(&format!("cleanup-{name}-{}", paths::random_hex(4)));
    let _ = fs::remove_dir_all(&root);
    let home = root.join("home");
    let work = home.join("Documents").join(paths::DATA_DIR).join("work");
    let projects_dir = home.join("Documents").join(paths::DATA_DIR).join("projects");
    let local_share_dir = home.join(".local").join("share");
    let cache_dir = home.join(".cache");
    let accounts_dir = local_share_dir.join(paths::DATA_DIR).join("accounts");
    let codemap_dir = local_share_dir.join(paths::DATA_DIR).join("codemap");
    let opt_dir = home.join(".local").join("opt");
    let install_dir = opt_dir.join("fridae");
    let private_dir = home.join(".config").join(paths::DATA_DIR);
    let chats_db = work.join("chats").join("chats.db");

    for d in [
        &home,
        &work,
        &work.join("chats"),
        &work.join("attachments"),
        &work.join("turns"),
        &work.join("trees"),
        &projects_dir.join("fridae"),
        &accounts_dir,
        &codemap_dir,
        &cache_dir.join("fridae-doing"),
        &cache_dir.join("uv"),
        &opt_dir,
        &install_dir,
        &private_dir,
    ] {
        fs::create_dir_all(d).unwrap();
    }
    fs::write(&chats_db, b"sqlite-placeholder").unwrap();

    let env = CleanupEnv {
        home,
        work,
        projects_dir,
        accounts_dir,
        codemap_dir,
        cache_dir,
        local_share_dir,
        opt_dir,
        install_dir,
        private_dir,
        chats_db,
        open_chat_ids: HashSet::new(),
        open_sessions: HashSet::new(),
        open_paths: Vec::new(),
        active_proc_strings: Vec::new(),
        active_proc_paths: Vec::new(),
    };
    (root, env)
}

fn write_bytes(p: &Path, size: usize) {
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(p, vec![b'x'; size]).unwrap();
}

fn git_ok(dir: &Path, args: &[&str]) {
    let (ok, out) = projects::git_in(dir, args);
    assert!(ok, "git {args:?} failed in {}: {out}", dir.display());
}

#[test]
fn audio_files_and_folders_containing_audio_are_never_deleted() {
    let (_root, env) = fixture("audio");

    // 1. Direct audio extensions
    for ext in ["wav", "mp3", "flac", "aiff", "aif", "ogg", "m4a", "opus", "WAV", "FLAC"] {
        assert!(is_audio_file(Path::new(&format!("track.{ext}"))));
    }
    assert!(!is_audio_file(Path::new("log.jsonl")));

    // 2. ~/music and Gemini tempmediaStorage and music-job trees are protected
    let music = env.home.join("music").join("song.wav");
    write_bytes(&music, 128);
    assert!(check_deletable(&music, &env, None).is_err());

    let tempmedia = env
        .accounts_dir
        .join("gemini-1")
        .join(".tempmediaStorage")
        .join("clip.flac");
    write_bytes(&tempmedia, 128);
    assert!(check_deletable(&tempmedia, &env, None).is_err());

    let music_wt = env
        .work
        .join("trees")
        .join("i-need-you-to-clean-music-3a8c1e");
    write_bytes(&music_wt.join("notes.txt"), 64);
    assert!(check_deletable(&music_wt, &env, None).is_err());

    // 3. Even inside an otherwise-safe release/cache folder, ANY nested audio file skips the whole folder!
    let rel_with_audio = env.projects_dir.join("fridae").join("release-3.0.10");
    write_bytes(&rel_with_audio.join("bundle.bin"), 4096);
    write_bytes(&rel_with_audio.join("deep/sub/stem.flac"), 1024);
    assert!(contains_audio(&rel_with_audio));
    assert!(check_deletable(&rel_with_audio, &env, None).is_err());
    assert!(safe_remove_path(&rel_with_audio, &env, None).is_err());
    assert!(rel_with_audio.exists());

    // 4. Sibling release folder without audio IS eligible
    let rel_clean = env.projects_dir.join("fridae").join("release-3.0.11");
    write_bytes(&rel_clean.join("bundle.bin"), 2048);
    assert!(!contains_audio(&rel_clean));
    assert!(check_deletable(&rel_clean, &env, None).is_ok());
}

#[test]
fn open_chats_logs_worktrees_and_turns_are_protected_while_closed_ones_are_found() {
    let (_root, mut env) = fixture("open-vs-closed");

    let open_wt = env.work.join("trees").join("proj-1").join("open-branch");
    let closed_wt = env.work.join("trees").join("proj-1").join("closed-branch");
    write_bytes(&open_wt.join("a.txt"), 500);
    write_bytes(&closed_wt.join("b.txt"), 500);

    env.open_chat_ids.insert("chat-open".into());
    env.open_sessions.insert("sess-open".into());
    env.open_paths.push(normalize(&open_wt));

    // Claude logs: one open, one closed, one unmatched
    let claude_proj = env.home.join(".claude").join("projects").join("p1");
    let claude_open = claude_proj.join("sess-open.jsonl");
    let claude_closed = claude_proj.join("sess-closed.jsonl");
    let claude_unmatched = claude_proj.join("sess-unknown.jsonl");
    write_bytes(&claude_open, 1000);
    write_bytes(&claude_closed, 2000);
    write_bytes(&claude_unmatched, 3000);

    // Codex rollouts: one open cwd, one closed worktree cwd, one unmatched
    let codex_dir = env.home.join(".codex").join("sessions").join("2026/12/29");
    fs::create_dir_all(&codex_dir).unwrap();
    let codex_open = codex_dir.join("rollout-open.jsonl");
    let codex_closed = codex_dir.join("rollout-closed.jsonl");
    let codex_unmatched = codex_dir.join("rollout-unknown.jsonl");
    fs::write(
        &codex_open,
        format!(
            "{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"cx-open\",\"cwd\":{}}}}}\n",
            serde_json::to_string(&open_wt.shown()).unwrap()
        ),
    )
    .unwrap();
    fs::write(
        &codex_closed,
        format!(
            "{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"cx-sub\",\"cwd\":{}}}}}\n",
            serde_json::to_string(&closed_wt.shown()).unwrap()
        ),
    )
    .unwrap();
    fs::write(
        &codex_unmatched,
        "{\"type\":\"session_meta\",\"payload\":{\"id\":\"cx-other\",\"cwd\":\"/some/other/dir\"}}\n",
    )
    .unwrap();

    // Turns repos: one for open chat, one for closed chat
    let turns_root = env.work.join("turns");
    let turn_open = crate::turns::repo_for(&turns_root, &open_wt);
    let turn_closed = crate::turns::repo_for(&turns_root, &closed_wt);
    write_bytes(&turn_open.join("refs/fridae/chat-open/1"), 400);
    write_bytes(&turn_closed.join("refs/fridae/chat-closed/1"), 800);

    let chats = vec![
        ChatInfo {
            id: "chat-open".into(),
            state: "active".into(),
            open: true,
            session: Some("sess-open".into()),
            project: None,
            tree_path: Some(open_wt.shown()),
        },
        ChatInfo {
            id: "chat-closed".into(),
            state: "active".into(),
            open: false,
            session: Some("sess-closed".into()),
            project: None,
            tree_path: Some(closed_wt.shown()),
        },
    ];

    let report = scan_with_env(&env, &chats, &MockDocker::absent());
    let logs = report
        .categories
        .iter()
        .find(|c| c.id == CAT_CLI_LOGS)
        .unwrap();
    let log_paths: HashSet<String> = logs.items.iter().map(|i| i.path.clone()).collect();
    assert!(log_paths.contains(&normalize(&claude_closed).shown()));
    assert!(log_paths.contains(&normalize(&codex_closed).shown()));
    assert!(!log_paths.contains(&normalize(&claude_open).shown()));
    assert!(!log_paths.contains(&normalize(&codex_open).shown()));
    assert!(!log_paths.contains(&normalize(&claude_unmatched).shown()));
    assert!(!log_paths.contains(&normalize(&codex_unmatched).shown()));

    let turns = report
        .categories
        .iter()
        .find(|c| c.id == CAT_TURNS_CLOSED)
        .unwrap();
    let turn_paths: HashSet<String> = turns.items.iter().map(|i| i.path.clone()).collect();
    assert!(turn_paths.contains(&normalize(&turn_closed).shown()));
    assert!(!turn_paths.contains(&normalize(&turn_open).shown()));

    // Running SAFE cleanup deletes ONLY closed logs, NEVER open logs, turns, or worktrees!
    let res = execute_with_env(
        &env,
        &chats,
        &MockDocker::absent(),
        &CleanupRequest {
            dry_run: false,
            include_safe: true,
            opt_in: Vec::new(),
            approved_worktrees: Vec::new(),
            trigger: "manual".into(),
        },
    );
    assert!(res.ok);
    assert!(!claude_closed.exists());
    assert!(!codex_closed.exists());
    assert!(claude_open.exists());
    assert!(codex_open.exists());
    assert!(claude_unmatched.exists());
    assert!(turn_open.exists());
    assert!(turn_closed.exists(), "safe cleanup must never delete opt-in turns");
    assert!(open_wt.exists());
    assert!(closed_wt.exists(), "safe cleanup must never delete opt-in worktrees");
}

#[test]
fn core_data_live_install_newest_rollback_and_tonight_switch_are_protected() {
    let (_root, env) = fixture("core-and-switch");

    // Core files
    assert!(check_deletable(&env.chats_db, &env, None).is_err());
    let att = env.work.join("attachments").join("photo.png");
    write_bytes(&att, 512);
    assert!(check_deletable(&att, &env, None).is_err());
    assert!(check_deletable(&env.install_dir, &env, None).is_err());
    assert!(check_deletable(&env.private_dir, &env, None).is_err());

    // Rollbacks: create two, make sure newest is protected and older is deletable
    let bak_old = env.opt_dir.join("fridae.bak-11111111-20261227-100000");
    let bak_new = env.opt_dir.join("fridae.bak-22222222-20261228-201737");
    write_bytes(&bak_old.join("bin"), 1024);
    sleep(millis(20));
    write_bytes(&bak_new.join("bin"), 1024);
    let newest = newest_rollback_dir(&env.opt_dir).unwrap();
    assert_eq!(newest, normalize(&bak_new));
    assert!(check_deletable(&bak_new, &env, Some(&newest)).is_err());
    assert!(check_deletable(&bak_old, &env, Some(&newest)).is_ok());

    // Tonight's switch + fallback package + deploy.lock
    let deploy_tonight = env.cache_dir.join("fridae-doing").join("deploy-tonight");
    write_bytes(&deploy_tonight.join("watch.sh"), 256);
    write_bytes(&deploy_tonight.join("stage/fridae"), 2048);

    let deploy_fallback = env.cache_dir.join("fridae-doing").join("deploy-b7f551d0");
    write_bytes(&deploy_fallback.join("stage/fridae"), 2048);

    let deploy_lock_dir = env.cache_dir.join("fridae-doing").join("deploy");
    write_bytes(&deploy_lock_dir.join("logs/deploy.lock"), 16);

    let deploy_old = env.cache_dir.join("fridae-doing").join("deploy-old123");
    write_bytes(&deploy_old.join("logs/old.log"), 1024);

    assert!(check_deletable(&deploy_tonight, &env, Some(&newest)).is_err());
    assert!(check_deletable(&deploy_fallback, &env, Some(&newest)).is_err());
    assert!(check_deletable(&deploy_lock_dir, &env, Some(&newest)).is_err());
    assert!(check_deletable(&deploy_old, &env, Some(&newest)).is_ok());

    let report = scan_with_env(&env, &[], &MockDocker::absent());
    let rels = report
        .categories
        .iter()
        .find(|c| c.id == CAT_OLD_RELEASES)
        .unwrap();
    let paths_found: HashSet<String> = rels.items.iter().map(|i| i.path.clone()).collect();
    assert!(paths_found.contains(&normalize(&bak_old).shown()));
    assert!(paths_found.contains(&normalize(&deploy_old).shown()));
    assert!(!paths_found.contains(&normalize(&bak_new).shown()));
    assert!(!paths_found.contains(&normalize(&deploy_tonight).shown()));
    assert!(!paths_found.contains(&normalize(&deploy_fallback).shown()));
    assert!(!paths_found.contains(&normalize(&deploy_lock_dir).shown()));
}

#[cfg(unix)]
#[test]
fn symlinks_escaping_allowed_roots_and_outside_paths_are_rejected() {
    use std::os::unix::fs::symlink;

    let (root, env) = fixture("symlinks");
    let outside = root.join("outside-precious");
    write_bytes(&outside.join("secret.txt"), 512);

    // 1. Direct outside path rejected
    assert!(check_deletable(&outside, &env, None).is_err());
    assert!(safe_remove_path(&outside, &env, None).is_err());
    assert!(outside.join("secret.txt").exists());

    // 2. Symlink inside allowed cache pointing outside is rejected
    let link_in_cache = env.cache_dir.join("fridae-xcheck").join("escape");
    fs::create_dir_all(link_in_cache.parent().unwrap()).unwrap();
    symlink(&outside, &link_in_cache).unwrap();
    assert!(check_deletable(&link_in_cache, &env, None).is_err());
    assert!(safe_remove_path(&link_in_cache, &env, None).is_err());
    assert!(outside.join("secret.txt").exists());

    // 3. Removing a directory containing a symlink to outside NEVER deletes the outside target
    let cache_dir = env.cache_dir.join("fridae-doing").join("target");
    write_bytes(&cache_dir.join("artifact.o"), 1024);
    symlink(&outside, cache_dir.join("link-out")).unwrap();
    safe_remove_path(&cache_dir, &env, None).unwrap();
    assert!(!cache_dir.exists());
    assert!(
        outside.join("secret.txt").exists(),
        "deleting a cache dir with an inner symlink must never delete the symlink target"
    );
}

#[test]
fn running_process_protects_in_use_cache_entries() {
    let (_root, mut env) = fixture("running-proc");

    let active_uv = env.cache_dir.join("uv").join("archive-v0").join("active-env");
    let idle_uv = env.cache_dir.join("uv").join("archive-v0").join("idle-env");
    write_bytes(&active_uv.join("python"), 2048);
    write_bytes(&idle_uv.join("wheel"), 2048);

    env.active_proc_paths.push(normalize(&active_uv.join("python")));

    let report = scan_with_env(&env, &[], &MockDocker::absent());
    let caches = report
        .categories
        .iter()
        .find(|c| c.id == CAT_BUILD_CACHES)
        .unwrap();
    let found: HashSet<String> = caches.items.iter().map(|i| i.path.clone()).collect();
    assert!(!found.contains(&normalize(&active_uv).shown()));
    assert!(found.contains(&normalize(&idle_uv).shown()));
}

#[test]
fn stale_worktrees_warn_and_skip_dirty_or_unpushed_unless_individually_ticked() {
    let (root, env) = fixture("worktrees");

    // Set up a bare remote + main repo so we can test pushed vs unpushed & clean vs dirty worktrees.
    let remote = root.join("remote.git");
    fs::create_dir_all(&remote).unwrap();
    git_ok(&remote, &["init", "--bare"]);

    let repo = env.projects_dir.join("demo");
    fs::create_dir_all(&repo).unwrap();
    git_ok(&repo, &["init", "-b", "main"]);
    git_ok(&repo, &["config", "user.email", "test@example.com"]);
    git_ok(&repo, &["config", "user.name", "Test"]);
    fs::write(repo.join("README.md"), "hello\n").unwrap();
    git_ok(&repo, &["add", "."]);
    git_ok(&repo, &["commit", "-m", "init"]);
    git_ok(&repo, &["remote", "add", "origin", &remote.shown()]);
    git_ok(&repo, &["push", "-u", "origin", "main"]);

    let wt_base = env.work.join("trees").join("demo-111111");
    fs::create_dir_all(&wt_base).unwrap();

    // 1. Clean + pushed worktree
    let wt_clean = wt_base.join("clean-branch");
    git_ok(&repo, &["worktree", "add", "-b", "fridae/clean-branch", &wt_clean.shown(), "main"]);

    // 2. Dirty worktree (uncommitted change)
    let wt_dirty = wt_base.join("dirty-branch");
    git_ok(&repo, &["worktree", "add", "-b", "fridae/dirty-branch", &wt_dirty.shown(), "main"]);
    fs::write(wt_dirty.join("uncommitted.txt"), "wip\n").unwrap();

    // 3. Unpushed commit worktree
    let wt_unpushed = wt_base.join("unpushed-branch");
    git_ok(&repo, &["worktree", "add", "-b", "fridae/unpushed-branch", &wt_unpushed.shown(), "main"]);
    fs::write(wt_unpushed.join("feature.txt"), "local commit\n").unwrap();
    git_ok(&wt_unpushed, &["add", "feature.txt"]);
    git_ok(&wt_unpushed, &["commit", "-m", "local unpushed work"]);

    let report = scan_with_env(&env, &[], &MockDocker::absent());
    let wt_cat = report
        .categories
        .iter()
        .find(|c| c.id == CAT_STALE_WORKTREES)
        .unwrap();

    let by_label: HashMap<&str, _> = wt_cat.items.iter().map(|i| (i.label.as_str(), i)).collect();
    let c_item = by_label["demo-111111/clean-branch"];
    let d_item = by_label["demo-111111/dirty-branch"];
    let u_item = by_label["demo-111111/unpushed-branch"];

    assert!(!c_item.needs_individual_tick);
    assert!(d_item.dirty && d_item.needs_individual_tick);
    assert!(u_item.unpushed_commits == 1 && u_item.needs_individual_tick);

    // Dry-run deletes NOTHING!
    let dry = execute_with_env(
        &env,
        &[],
        &MockDocker::absent(),
        &CleanupRequest {
            dry_run: true,
            include_safe: true,
            opt_in: vec![CAT_STALE_WORKTREES.into()],
            approved_worktrees: vec![d_item.id.clone()],
            trigger: "manual".into(),
        },
    );
    assert!(dry.dry_run);
    assert!(wt_clean.exists() && wt_dirty.exists() && wt_unpushed.exists());

    // Execute with stale_worktrees opt-in, WITHOUT ticking dirty/unpushed individually:
    // ONLY clean worktree is removed; dirty & unpushed are SKIPPED!
    let res1 = execute_with_env(
        &env,
        &[],
        &MockDocker::absent(),
        &CleanupRequest {
            dry_run: false,
            include_safe: false,
            opt_in: vec![CAT_STALE_WORKTREES.into()],
            approved_worktrees: Vec::new(),
            trigger: "manual".into(),
        },
    );
    assert!(res1.ok);
    assert!(!wt_clean.exists(), "clean worktree should be removed");
    assert!(wt_dirty.exists(), "dirty worktree must be skipped unless individually ticked");
    assert!(wt_unpushed.exists(), "unpushed worktree must be skipped unless individually ticked");
    assert_eq!(res1.skipped_count, 2);

    // Now tick ONLY the dirty worktree individually: dirty is removed, unpushed STILL skipped!
    let res2 = execute_with_env(
        &env,
        &[],
        &MockDocker::absent(),
        &CleanupRequest {
            dry_run: false,
            include_safe: false,
            opt_in: Vec::new(),
            approved_worktrees: vec![d_item.id.clone()],
            trigger: "manual".into(),
        },
    );
    assert!(res2.ok);
    assert!(!wt_dirty.exists(), "individually ticked dirty worktree should be removed");
    assert!(wt_unpushed.exists(), "unticked unpushed worktree must remain");
}

#[test]
fn opt_in_weights_docker_and_logging_work_only_when_selected() {
    let (_root, env) = fixture("optin-and-log");

    let weight = env.local_share_dir.join("olos").join("weights").join("model.safetensors");
    write_bytes(&weight, 4096);
    let docker = MockDocker::with(vec![DockerImageInfo {
        id: "sha256:deadbeef123456".into(),
        label: "unused/img:latest (deadbeef1234)".into(),
        bytes: 8192,
    }]);

    // Safe-only run leaves weights & docker untouched
    let r_safe = execute_with_env(
        &env,
        &[],
        &docker,
        &CleanupRequest {
            dry_run: false,
            include_safe: true,
            opt_in: Vec::new(),
            approved_worktrees: Vec::new(),
            trigger: "scheduled".into(),
        },
    );
    assert!(r_safe.ok);
    assert!(weight.exists());
    assert!(lock(&docker.removed).is_empty());

    // Opt-in run removes both and logs the run
    let r_opt = execute_with_env(
        &env,
        &[],
        &docker,
        &CleanupRequest {
            dry_run: false,
            include_safe: false,
            opt_in: vec![CAT_OLD_WEIGHTS.into(), CAT_DOCKER_IMAGES.into()],
            approved_worktrees: Vec::new(),
            trigger: "manual".into(),
        },
    );
    assert!(r_opt.ok);
    assert!(!weight.exists());
    assert_eq!(lock(&docker.removed).as_slice(), &["sha256:deadbeef123456"]);

    let logs = read_recent_logs(&env.work, 10);
    assert_eq!(logs.len(), 2);
    assert_eq!(logs[0].trigger, "manual");
    assert_eq!(logs[0].freed_bytes, 4096 + 8192);
    assert_eq!(logs[1].trigger, "scheduled");
}

#[test]
fn auto_cleanup_schedule_and_low_disk_rules() {
    let day = 86_400.0;
    let base = 1_700_000_000.0;
    let mut s = CleanupSettings {
        auto_enabled: true,
        interval_days: 5,
        low_disk_gb: 5.0,
        last_run_at: None,
        last_freed_bytes: 0,
        last_trigger: None,
        first_seen_at: Some(base),
    };

    // 4 days in, plenty of disk -> not due
    assert_eq!(auto_trigger_due(&s, base + 4.0 * day, 40_000_000_000), None);
    // 5 days in, plenty of disk -> scheduled
    assert_eq!(
        auto_trigger_due(&s, base + 5.0 * day, 40_000_000_000),
        Some("scheduled")
    );
    // 1 day in, disk drops below 5 GB -> low_disk early trigger!
    assert_eq!(
        auto_trigger_due(&s, base + 1.0 * day, 3_000_000_000),
        Some("low_disk")
    );
    // Cooldown prevents tight loop immediately after a low_disk run
    s.last_run_at = Some(base + 1.0 * day);
    assert_eq!(
        auto_trigger_due(&s, base + 1.0 * day + 600.0, 3_000_000_000),
        None
    );
    assert_eq!(
        auto_trigger_due(&s, base + 1.0 * day + 7.0 * 3600.0, 3_000_000_000),
        Some("low_disk")
    );
    // Disabled -> never triggers
    s.auto_enabled = false;
    assert_eq!(auto_trigger_due(&s, base + 30.0 * day, 1_000_000_000), None);
}

#[test]
fn tree_path_from_json_reads_stored_paths_independently_of_work_root() {
    let raw = r#"{"base":"main","branch":"fridae/test","path":"/custom/work/trees/repo/branch","sub":""}"#;
    assert_eq!(
        super::scan::tree_path_from_json(Some(raw)).as_deref(),
        Some("/custom/work/trees/repo/branch")
    );
    let fallback = r#"{"folder":"/custom/work/trees/repo/fallback"}"#;
    assert_eq!(
        super::scan::tree_path_from_json(Some(fallback)).as_deref(),
        Some("/custom/work/trees/repo/fallback")
    );
    assert_eq!(super::scan::tree_path_from_json(None), None);
}
