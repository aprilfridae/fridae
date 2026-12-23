use super::testing::*;
use crate::{agents, app_mcp::drop_chat, projects::git_in};
use serde_json::json;
use std::{fs, path::Path};

#[test]
fn worktree_swarm_uses_separate_owned_branches_from_the_lead_and_replays() {
    let _s = serial();
    let a = caller(true);
    let dir = project_dir("swarm-copies");
    let root = Path::new(&dir);
    let git = |args: &[&str]| {
        let (ok, out) = git_in(root, args);
        assert!(ok, "{out}");
        out
    };
    git(&["init", "-q", "-b", "main"]);
    fs::write(root.join("track"), "original").unwrap();
    git(&["add", "track"]);
    git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "commit",
        "-qm",
        "base",
    ]);
    a.set_running_for_test(false);
    assert!(a.set_project(&dir));
    a.want_workspace(true, None).unwrap();
    a.ready_tree("my lead");
    let lead = a.tree().unwrap();
    // A Windows checkout after editing web files with LF line endings.
    git(&["config", "core.autocrlf", "true"]);
    git(&["config", "core.safecrlf", "warn"]);
    fs::write(lead.folder().join("track"), "lead edits\n").unwrap();
    fs::write(lead.folder().join("notes"), "local").unwrap();
    fs::write(lead.folder().join(".env"), "private").unwrap();
    a.set_running_for_test(true);
    let args = json!({"action":"start","tasks":[{"title":"Mix","message":"First"},{"title":"Mix","message":"Second"}],"clientRequestId":"same-call"});
    let r = ok(&call(&a, "worktree_swarm", args.clone()));
    let mut retry = args;
    retry["action"] = json!(" start ");
    assert_eq!(ok(&call(&a, "worktree_swarm", retry)), r);
    until("both worker launches to settle", || {
        agents::helpers_of(&a.id)
            .iter()
            .all(|w| !w.worker_pending())
    });
    let workers = r["workers"].as_array().unwrap();
    assert_eq!(workers.len(), 2);
    assert_eq!(agents::helpers_of(&a.id).len(), 2);
    assert_ne!(workers[0]["branch"], workers[1]["branch"]);
    assert_ne!(workers[0]["folder"], workers[1]["folder"]);
    let mut tasks = Vec::new();
    for (i, w) in workers.iter().enumerate() {
        let worker = agents::get(w["chatId"].as_str().unwrap()).unwrap();
        assert!(worker.is_subagent());
        assert_eq!(worker.parent().as_deref(), Some(a.id.as_str()));
        let tree = worker.tree().unwrap();
        assert_eq!(tree.base, lead.branch);
        assert_eq!(tree.branch, w["branch"]);
        assert_eq!(worker.work_folder().unwrap(), w["folder"]);
        assert_eq!(worker.tree_api("status")["state"]["borrowed"], false);
        let path = tree.folder();
        assert_eq!(
            fs::read_to_string(path.join("track")).unwrap().replace("\r\n", "\n"),
            "lead edits\n"
        );
        assert_eq!(fs::read_to_string(path.join("notes")).unwrap(), "local");
        assert!(!path.join(".env").exists());
        tasks.push(std::thread::spawn(move || {
            fs::write(path.join("track"), format!("mix {i}")).unwrap()
        }));
    }
    for t in tasks {
        t.join().unwrap();
    }
    let wait = json!({"action":"wait","swarmId":r["swarmId"],"timeoutMs":5000});
    let other = caller(true);
    assert!(call(&other, "worktree_swarm", wait.clone())["isError"] == true);
    drop_chat(&other);
    let fast = agents::get(workers[0]["chatId"].as_str().unwrap()).unwrap();
    fast.set_running_for_test(true);
    let poll =
        json!({"action":"wait","timeoutMs":0,"swarmId":r["swarmId"],"clientRequestId":"same-call"});
    let pending = ok(&call(&a, "worktree_swarm", poll.clone()));
    assert_eq!(pending["timedOut"], true);
    assert_eq!(pending["done"], false);
    let cancelled = crate::app_mcp::call_tool(
        &scope(&a),
        "worktree_swarm",
        wait.clone(),
        &std::sync::atomic::AtomicBool::new(true),
        crate::app_mcp::exposure::Mode::Full,
    )
    .unwrap();
    assert_eq!(err(&cancelled).0, "cancelled");
    assert_eq!(cancelled["structuredContent"]["done"], true);
    assert!(fast.worker_pending());

    assert_eq!(
        agents::purge_stale_helpers(agents::helpers_of(&a.id), f64::MAX, 0.0, 0.0),
        0
    );
    a.set_running_for_test(false);
    assert_eq!(
        agents::purge_stale_helpers(agents::helpers_of(&a.id), f64::MAX, 0.0, 0.0),
        0
    );
    a.set_running_for_test(true);
    fast.set_running_for_test(false);
    assert_eq!(ok(&call(&a, "worktree_swarm", poll))["done"], true);
    let report = ok(&call(&a, "worktree_swarm", wait));
    assert_eq!(report["done"], true, "{report}");
    for (i, w) in workers.iter().enumerate() {
        let path = Path::new(w["folder"].as_str().unwrap());
        assert_eq!(
            fs::read_to_string(path.join("track")).unwrap(),
            format!("mix {i}")
        );
        assert_eq!(git_in(path, &["branch", "--show-current"]).1, w["branch"]);
        let worker = agents::get(w["chatId"].as_str().unwrap()).unwrap();
        let tree = worker.tree().unwrap();
        assert!(crate::chat_tree::valid_worker(&tree));
        assert!(git_in(path, &["checkout", "-q", "--detach"]).0);
        assert!(!crate::chat_tree::valid_worker(&tree));
        git(&["worktree", "remove", "--force", path.to_str().unwrap()]);
        assert!(!crate::chat_tree::valid_worker(&tree));
        agents::purge_helper(&worker.id);
    }
    assert_eq!(fs::read_to_string(root.join("track")).unwrap(), "original");
    assert_eq!(
        fs::read_to_string(lead.folder().join("track")).unwrap(),
        "lead edits\n"
    );
    git(&["worktree", "remove", "--force", &lead.path]);
    drop_chat(&a);
}

#[test]
fn worktree_swarm_rejects_invalid_batches_and_never_starts_in_the_shared_folder() {
    let _s = serial();
    let a = caller(true);
    let dir = project_dir("swarm-no-commit");
    a.set_running_for_test(false);
    assert!(a.set_project(&dir));
    a.set_running_for_test(true);
    let start = json!({"action":"start","tasks":[{"title":"One","message":"build"}]});
    assert!(
        err(&call(&a, "worktree_swarm", start.clone()))
            .1
            .contains("Git")
    );
    let failed = a.log_snapshot().into_iter().rev().find(|e| e["kind"] == "apptool" && e["status"] == "failed").unwrap();
    assert!(failed["label"].as_str().unwrap().contains("Git"), "{failed}");
    assert!(git_in(Path::new(&dir), &["init", "-q", "-b", "main"]).0);
    assert!(
        err(&call(&a, "worktree_swarm", start.clone()))
            .1
            .contains("commit")
    );
    assert!(
        git_in(
            Path::new(&dir),
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "--allow-empty",
                "-qm",
                "first"
            ]
        )
        .0
    );
    let bad = json!({"action":"start","tasks":[{"title":"One","message":"Good"},{"title":"Two","message":" "}]});
    assert_eq!(err(&call(&a, "worktree_swarm", bad)).0, "invalid_request");
    // A late account failure after both checkouts have been made must undo the entire batch.
    let bad_account = json!({"action":"start","tasks":[{"title":"One","message":"Good"},{"title":"Two","message":"Other","modelSelection":{"ai":"claude","account":"unconfigured-swarm-account"}}]});
    assert!(
        err(&call(&a, "worktree_swarm", bad_account))
            .1
            .contains("account")
    );
    assert!(agents::helpers_of(&a.id).is_empty());
    assert!(
        git_in(Path::new(&dir), &["branch", "--list", "fridae/*"])
            .1
            .is_empty()
    );
    a.set_running_for_test(false);
    assert!(a.set_ai("gemini"));
    a.set_running_for_test(true);
    let conflicting = json!({"action":"start","tasks":[{"title":"One","message":"Check","modelSelection":{"ai":"gemini","account":"other"}}]});
    assert!(
        err(&call(&a, "worktree_swarm", conflicting))
            .1
            .contains("same Gemini account")
    );
    a.set_parent_for_test(Some("another"));
    assert_eq!(
        err(&call(&a, "worktree_swarm", start)).0,
        "capability_denied"
    );
    drop_chat(&a);
}

#[test]
fn worktree_swarm_from_an_agent_without_a_project_requires_a_real_target() {
    let _s = serial();
    let a = caller(true);
    let dir = project_dir("swarm-explicit");
    let root = Path::new(&dir);
    assert!(git_in(root, &["init", "-q", "-b", "main"]).0);
    assert!(
        git_in(
            root,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "--allow-empty",
                "-qm",
                "base"
            ]
        )
        .0
    );
    crate::projects::add(&dir, Some("plain")).unwrap();
    let mut start = json!({"action":"start","tasks":[{"title":"Test","message":"Check the code"}]});
    assert_eq!(
        err(&call(&a, "worktree_swarm", start.clone())).0,
        "invalid_request"
    );
    start["projectId"] = json!("nonexistent");
    assert!(call(&a, "worktree_swarm", start.clone())["isError"] == true);
    start["projectId"] = json!(crate::app_mcp::project_id(&dir));
    let result = ok(&call(&a, "worktree_swarm", start));
    let w = &result["workers"][0];
    assert_eq!(result["sourceFolder"], dir);
    until("worker launch to settle", || {
        agents::helpers_of(&a.id)
            .iter()
            .all(|w| !w.worker_pending())
    });
    let path = w["folder"].as_str().unwrap();
    assert_ne!(path, dir);
    assert!(git_in(root, &["worktree", "remove", "--force", path]).0);
    agents::purge_helper(w["chatId"].as_str().unwrap());
    drop_chat(&a);
}

#[test]
fn swarm_wait_error_ends_polling_and_stale_retries_do_not_touch_the_chat() {
    let _s = serial();
    let a = caller(true);
    let wait = json!({"action":"wait","swarmId":"missing"});
    let missing = call(&a, "worktree_swarm", wait.clone());
    assert_eq!(a.log_snapshot().last().unwrap()["status"], "failed");
    a.set_running_for_test(false);
    let before = a.log_snapshot().len();
    for _ in 0..8 {
        let reply = call(&a, "worktree_swarm", wait.clone());
        assert_eq!(err(&reply).0, "parent_not_active");
        let failure: serde_json::Value =
            serde_json::from_str(reply["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(failure["done"], true);
        assert_eq!(failure["timedOut"], false);
    }
    assert_eq!(a.log_snapshot().len(), before);
    assert_eq!(err(&missing).0, "run_not_found");
    assert_eq!(missing["structuredContent"]["done"], true);
    drop_chat(&a);
}

#[test]
fn jj_swarm_uses_distinct_workspaces_and_preserves_the_project() {
    use crate::paths::Start;
    let Some(jj) = crate::paths::which("jj") else {
        return;
    };
    let _s = serial();
    let a = caller(true);
    let dir = project_dir("swarm-jj");
    let root = Path::new(&dir);
    assert!(
        std::process::Command::new(jj)
            .current_dir(root)
            .args(["git", "init", "--no-colocate", "."])
            .run_output()
            .unwrap()
            .status
            .success()
    );
    fs::write(root.join("a.txt"), "source").unwrap();
    a.set_running_for_test(false);
    assert!(a.set_project(&dir));
    a.want_workspace(true, Some("jj")).unwrap();
    assert!(a.ready_tree("lead"));
    let lead = a.tree().unwrap();
    assert!(lead.is_jj());
    assert!(!root.join(".git").exists());
    fs::write(lead.folder().join("a.txt"), "lead").unwrap();
    a.set_running_for_test(true);
    let r = ok(&call(
        &a,
        "worktree_swarm",
        json!({"action":"start","tasks":[{"title":"One","message":"Test A"},{"title":"Two","message":"Test B"}]}),
    ));
    until("workers to settle", || {
        agents::helpers_of(&a.id)
            .iter()
            .all(|w| !w.worker_pending())
    });
    let w = r["workers"].as_array().unwrap();
    assert_eq!(w.len(), 2);
    assert_eq!(w[0]["base"], w[1]["base"]);
    assert_ne!(w[0]["folder"], w[1]["folder"]);
    for row in w {
        assert_eq!(row["method"], "jj");
        let f = Path::new(row["folder"].as_str().unwrap()).join("a.txt");
        assert_eq!(fs::read_to_string(&f).unwrap(), "lead");
        fs::write(f, "worker").unwrap();
        agents::purge_helper(row["chatId"].as_str().unwrap());
    }
    assert_eq!(
        fs::read_to_string(lead.folder().join("a.txt")).unwrap(),
        "lead"
    );
    assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "source");
    drop_chat(&a);
}
