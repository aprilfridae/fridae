//! Evidence belongs to an execution, independently of the lead reading its report.
//! The worker machine runs the command. GitHub status comes from the shared PR refresh.
use super::*;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Proof {
    pub ticket: String,
    pub state: String,
    pub head: String,
    pub branch: String,
    pub base: String,
    pub diff: String,
    pub repo: String,
    pub number: u64,
    pub url: String,
    pub snapshot: String,
    pub command: String,
    pub exit: Option<i32>,
    pub output: String,
    pub result: String,
    pub at: f64,
    pub summary: String,
}

impl Proof {
    pub fn passed(&self) -> bool {
        self.state == "passed"
    }
    fn fail(&mut self, why: &str) {
        self.state = "failed".into();
        self.result = clamp_chars(why, 600);
    }

    fn receive(&mut self, pr: &Value) {
        if self.number == 0
            || self.repo.is_empty()
            || pr.uint("number") != self.number
            || pr.text("repo") != self.repo
            || pr.text("branch") != self.branch
            || pr["fork"] == true
        {
            return;
        }
        let checks = &pr["checks"];
        if pr.text("head") != self.head {
            self.fail("The PR revision changed. Verify the updated branch.");
        } else if pr["state"] == "closed" {
            self.fail("The pull request was closed.");
        } else if checks.items("failed").next().is_some() && checks.uint("done") == checks.uint("total") && checks["readable"] == true {
            self.fail(&format!("CI failed on #{}: {}", self.number, checks.items("failed").filter_map(Value::as_str).joined(", ")));
        } else if checks.items("failed").next().is_none()
            && checks.uint("total") > 0
            && checks.uint("total") == checks.uint("done")
            && checks["readable"] == true
            && checks["green"] == true
        {
            self.state = "passed".into();
            self.result = format!("{} checks passed on #{}", checks.uint("total"), self.number);
        } else {
            self.state = "ci".into();
            self.result = format!("Waiting for green CI on #{}", self.number);
        }
    }
}

pub(super) fn commands(project: &Path, dir: &Path, files: &[String]) -> Vec<String> {
    let scripts = crate::project_scripts::list_scripts_for(project, dir).0;
    for name in ["verify", "test"] {
        if let Some(s) = scripts.iter().find(|s| s.name.eq_ignore_ascii_case(name) || s.id == name) {
            return vec![s.command.clone()];
        }
    }
    let touches = |prefix: &str| files.iter().any(|f| f.starts_with(prefix));
    let mut cmds = Vec::new();
    if dir.join("Cargo.toml").is_file() {
        cmds.push("cargo test".into());
    }
    if touches("app-rs/") && dir.join("app-rs/Cargo.toml").is_file() {
        cmds.push("cargo test --manifest-path app-rs/Cargo.toml".into());
    }
    if touches("ui/") && dir.join("ui/tests/run.mjs").is_file() {
        cmds.push("node ui/tests/run.mjs".into());
    }
    if dir.join("go.mod").is_file() {
        cmds.push("go test ./...".into());
    }
    if let Some(pkg) = read_json(dir.join("package.json"))
        && pkg["scripts"]["test"].is_string()
    {
        cmds.push("npm test".into());
    }
    if files.iter().any(|f| f.ends_with(".py")) {
        if dir.join("pyproject.toml").is_file() || dir.join("pytest.ini").is_file() {
            cmds.push("python -m pytest".into());
        } else if fs::read_dir(dir.join("tests")).is_ok_and(|mut it| {
            it.any(|e| e.is_ok_and(|e| e.file_name().to_string_lossy().starts_with("test") && e.path().extension() == Some(OsStr::new("py"))))
        }) {
            cmds.push("python -m unittest discover -s tests".into());
        }
    }
    cmds
}

fn inspect(chat: &str, project: &str, p: &mut Proof) -> Result {
    crate::orchestrator::EFFECTS.await_pending(chat);
    let a = agents::get(chat).ok_or("The chat closed before verification.")?;
    let tree = a.tree();
    let dir = tree.as_ref().map_or_else(|| PathBuf::from(project), |t| t.folder());
    let log = a.log_snapshot();
    if log.iter().rev().find(|e| e["kind"] == "changes").is_some_and(|e| e["missed"].is_string()) && tree.is_none() {
        bail!("Change capture was incomplete. Verify in a fresh checkout.");
    }
    let mut files: Vec<String> =
        log.iter().filter(|e| e["kind"] == "changes").flat_map(|e| e.items("files")).map(|f| f.text("path").to_string()).collect();
    if let Some(t) = &tree {
        p.branch = t.branch.clone();
        if !t.is_jj() {
            let git = |args: &[&str]| -> Result<String> {
                let (ok, text) = projects::git_in(Path::new(&t.path), args);
                if ok { Ok(text.trim().to_owned()) } else { Err("Could not inspect the job branch.".into()) }
            };
            p.head = git(&["rev-parse", "HEAD"])?;
            if git(&["branch", "--show-current"])? != t.branch {
                bail!("The job is on a different branch.");
            }
            let base = crate::chat_tree::tip_of(Path::new(project), &t.base);
            files.extend(git(&["diff", "--name-only", &format!("{base}...HEAD"), "--"])?.lines().map(String::from));
            let status = git(&["status", "--porcelain", "--untracked-files=all"])?;
            files.extend(status.lines().map(|s| s.split_once(' ').map_or(s, |(_, path)| path.trim_start()).to_owned()));
            let pull = crate::pulls::brief(project, &t.branch);
            if !pull.is_null() {
                p.base = pull.text("base").into();
                p.diff = git(&["diff", "--shortstat", &format!("{base}...HEAD"), "--"]).unwrap_or_default();
                p.number = pull.uint("number");
                p.repo = pull.text("repo").into();
                p.url = pull.text("url").into();
                if !status.is_empty() || (!p.repo.is_empty() && p.head != pull.text("head")) {
                    bail!("Update the PR with the job’s current changes before verification.");
                }
            }
        }
    }
    let code = files.iter().any(|f| !f.ends_with(".md") && !f.ends_with(".txt") && !f.starts_with(".fridae/"));
    if code {
        let tests = commands(Path::new(project), &dir, &files);
        if tests.is_empty() && p.repo.is_empty() {
            bail!("No test found. Add a test or a project script called Verify with a concrete check.");
        }
        let before = crate::turns::verification_tree(&dir, chat)?;
        p.snapshot = before.clone();
        for cmd in tests {
            if !current(chat, &p.ticket) {
                bail!("Superseded.");
            }
            let name = crate::compact::mask(&cmd);
            p.command = if p.command.is_empty() { name } else { format!("{} && {name}", p.command) };
            let out = crate::task_queue::run_verify_cmd(&dir, &cmd, 900);
            p.exit = out.exit_code;
            p.output = out.output_tail.chars().rev().take(420).collect::<Vec<_>>().into_iter().rev().collect();
            if !out.passed {
                bail!("Verification failed (exit {}): {}", out.exit_code.map_or_else(|| "unknown".into(), |x| x.to_string()), p.output);
            }
        }
        if before != crate::turns::verification_tree(&dir, chat)? {
            bail!("Files changed during verification. Run the job again.");
        }
        if p.head.is_empty() {
            p.head = before;
        }
    }
    if let Some(t) = &tree
        && !t.is_jj()
        && projects::git_in(Path::new(&t.path), &["rev-parse", "HEAD"]).1.trim() != p.head
    {
        bail!("The checked commit changed during verification.");
    }
    p.state = "passed".into();
    p.result = if code { "Local checks passed" } else { "No code changes" }.into();
    if !p.repo.is_empty() {
        p.state = "ci".into();
        p.result = format!("Waiting for green CI on #{}", p.number);
        if let Some(seen) = crate::pulls::observed(project, p.number, &p.repo)
            && seen["head"] == p.head
            && seen["checks"].items("failed").next().is_none()
        {
            p.receive(&seen);
        }
    }
    Ok(())
}

fn current(chat: &str, ticket: &str) -> bool {
    job_of(chat).and_then(|(_, j)| j.proof).or_else(|| lent::proof(chat)).is_some_and(|p| p.ticket == ticket)
}

pub(super) fn start(chat: &str, note: &str) -> bool {
    let Some(a) = agents::get(chat) else { return false };
    let Some(project) = a.project() else { return false };
    // A shared-folder chat that only produced a report needs no shell command.
    if a.tree().is_none() {
        crate::orchestrator::EFFECTS.await_pending(chat);
        if !a.log_snapshot().iter().any(|e| e["kind"] == "changes") {
            return false;
        }
    }
    let p = Proof { ticket: paths::random_hex(12), state: "testing".into(), summary: note.into(), at: paths::now_secs(), ..Default::default() };
    if !store(chat, &p, true) {
        return false;
    }
    let chat = chat.to_owned();
    thread::spawn(move || {
        let mut proof = p;
        if let Err(e) = inspect(&chat, &project, &mut proof) {
            proof.fail(&e);
        }
        if store(&chat, &proof, false) && proof.state == "ci" { crate::pulls::wake(); }
    });
    true
}

pub(super) fn outcome(p: &Proof) -> (&'static str, String) {
    match p.state.as_str() {
        "passed" => (DONE, p.summary.clone()),
        "failed" => (FAILED, p.result.clone()),
        "ci" => (WORKING, p.result.clone()),
        _ => (WORKING, "Verifying changes".into()),
    }
}

pub(super) fn store(chat: &str, p: &Proof, begin: bool) -> bool {
    let Some((project, job)) = job_of(chat) else {
        let applied = lent::record(chat, p, begin);
        if applied { handoff::save(chat, None); }
        return applied;
    };
    let (state, note) = outcome(p);
    let applied = change(&project, |m| {
        let Some(j) = m.jobs.iter_mut().find(|j| j.id == job.id && j.chat == chat) else { return false };
        if j.state == STOPPED || (!begin && j.proof.as_ref().is_none_or(|x| x.ticket != p.ticket)) {
            return false;
        }
        if j.proof.as_ref() == Some(p) {
            return false;
        }
        j.repairs.reset_if_green(p);
        j.proof = Some(p.clone());
        if state == WORKING {
            j.note = note;
            j.state = WORKING.into();
            j.checked = false;
            j.news = false;
        } else {
            m.ended(&job.id, state, note);
        }
        true
    }) == Some(true);
    if applied { handoff::save(chat, None); }
    if applied && p.passed() && p.number != 0 { let _ = combined::start(&project, &job.id, "", true); }
    if applied && state != WORKING {
        wake(&project);
        pump(&project);
    }
    applied
}

/// Called by the one shared PR refresh, including after a restart. Never starts a chat watcher.
pub(crate) fn observed(pr: &Value) {
    let chat = pr.text("chat");
    if chat.is_empty() {
        return;
    }
    let Some(mut p) = job_of(chat).and_then(|(_, j)| j.proof).or_else(|| lent::proof(chat)) else { return };
    if !matches!(p.state.as_str(), "ci" | "passed") || p.number == 0 {
        return;
    }
    let old = p.clone();
    p.receive(pr);
    if p.state == "failed" && pr["state"] == "open" && pr["head"] == p.head && pr["checks"].items("failed").next().is_some() {
        match repair::route(chat, &old, &p) {
            Ok(()) => return,
            Err(why) => p.fail(&format!("{why} {}", p.result)),
        }
    }
    if p != old {
        store(chat, &p, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_green_ci_on_the_owned_revision_releases_work() {
        let initial = Proof { repo: "a/b".into(), branch: "w".into(), number: 7, head: "sha".into(), state: "ci".into(), ..Default::default() };
        let pr = json!({"repo":"a/b","branch":"w","number":7,"head":"sha","state":"open",
            "checks":{"done":2,"total":2,"failed":[],"readable":true,"green":true}});
        for (pointer, value, state) in [
            ("/head", json!("old"), "failed"),
            ("/checks/failed", json!(["linux"]), "failed"),
            ("/checks/readable", json!(false), "ci"),
            ("/checks/done", json!(1), "ci"),
            ("/checks/green", json!(false), "ci"),
            ("/checks/total", json!(0), "ci"),
            ("/number", json!(8), "ci"),
            ("/state", json!("closed"), "failed"),
            ("/state", json!("open"), "passed"),
        ] {
            let mut p = initial.clone();
            let mut row = pr.clone();
            *row.pointer_mut(pointer).unwrap() = value;
            p.receive(&row);
            assert_eq!(p.state, state, "{pointer}");
        }
    }

    #[test]
    fn project_verifier_precedes_automatic_suite_selection() {
        let _s = crate::app_mcp::tools::testing::serial();
        let r = super::super::tests::Rig::new("verify-suites");
        let path = Path::new(&r.project);
        let files = ["src/lib.rs".into()];
        assert!(commands(path, path, &files).is_empty());
        fs::write(path.join("Cargo.toml"), "").unwrap();
        assert_eq!(commands(path, path, &files), ["cargo test"]);
        fs::write(path.join("fridae.json"), r#"{"scripts":[{"name":"Verify","command":"cargo test --locked"}]}"#).unwrap();
        assert_eq!(commands(path, path, &files), ["cargo test --locked"]);
    }
}
