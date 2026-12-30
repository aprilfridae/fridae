//! Per-request integration evidence for the lead. The source checkout is read-only.
use super::*;

fn members<'a>(m: &'a Manager, request: &str) -> impl Iterator<Item = &'a Job> {
    m.jobs
        .iter()
        .filter(move |j| !request.is_empty() && j.bill.request == request)
}

fn pull(j: &Job) -> Option<&verify::Proof> {
    j.proof
        .as_ref()
        .filter(|p| p.number != 0 && !p.repo.is_empty())
}

fn identity(m: &Manager, request: &str) -> String {
    paths::sha256(
        json!(
            members(m, request)
                .map(|j| {
                    json!([
                        j.id,
                        j.after,
                        j.alternative,
                        j.state,
                        j.proof
                            .as_ref()
                            .map(|p| (&p.ticket, &p.state, &p.repo, p.number, &p.head, &p.base))
                    ])
                })
                .collect::<Vec<_>>()
        )
        .to_string(),
    )
}

pub(super) fn selection<'a>(m: &'a Manager, request: &str, choice: &str) -> Result<Vec<&'a Job>> {
    let jobs: Vec<_> = members(m, request).collect();
    let alternatives = jobs.iter().any(|j| j.alternative);
    if alternatives && !jobs.iter().any(|j| j.alternative && j.id == choice) {
        bail!("Compare the alternatives and choose one job in this request.");
    }
    if !alternatives && !choice.is_empty() {
        bail!("No alternatives in this request.");
    }
    let mut selected = Vec::new();
    for j in &jobs {
        if j.alternative && j.id != choice {
            continue;
        }
        if let Some(p) = pull(j)
            && !p.base.is_empty()
            && jobs.iter().any(|x| {
                x.alternative
                    && x.id != choice
                    && pull(x).is_some_and(|other| other.branch == p.base)
            })
        {
            bail!("{} targets an unselected alternative.", j.id);
        }
        if j.after.iter().any(|id| {
            jobs.iter()
                .any(|x| x.id == *id && x.alternative && x.id != choice)
        }) {
            bail!("{} depends on an unselected solution.", j.id);
        }
        if j.state != DONE || j.proof.as_ref().is_some_and(|p| !p.passed()) {
            bail!("Waiting for {} to pass.", j.id);
        }
        if pull(j).is_some() {
            selected.push(*j);
        } else if j.alternative {
            bail!("The chosen job has no verified PR.");
        }
    }
    if selected.is_empty() || (selected.len() < 2 && !alternatives) {
        bail!("At least two related PRs are needed.");
    }
    Ok(selected)
}

fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let (ok, text) = projects::git_in(dir, args);
    if !ok {
        return Err(clamp_chars(&crate::compact::mask(&text), 360));
    }
    Ok(text.trim().to_string())
}

fn revision(dir: &Path, name: &str) -> Result<String> {
    let sha = git(
        dir,
        &[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("{name}^{{commit}}"),
        ],
    )?;
    if !matches!(sha.len(), 40 | 64) || !sha.bytes().all(|c| c.is_ascii_hexdigit()) {
        bail!("Invalid commit.");
    }
    Ok(sha)
}

// A stack can target another member's branch. It must terminate at one common base.
fn base(dir: &Path, jobs: &[&Job]) -> Result<String> {
    let parts: Vec<_> = jobs.iter().filter_map(|j| pull(j)).collect();
    let first = parts.first().ok_or("No PRs to combine.")?;
    let mut roots = HashSet::new();
    for p in &parts {
        if p.repo != first.repo || p.base.is_empty() || p.branch.is_empty() {
            bail!("Missing base or different repository.");
        }
        let mut link = p;
        for _ in 0..parts.len() {
            let Some(parent) = parts.iter().find(|x| x.branch == link.base) else {
                roots.insert(&link.base);
                break;
            };
            link = parent;
            if link.branch == p.branch {
                bail!("Circular PR bases.");
            }
        }
    }
    if roots.len() != 1 {
        bail!("These PRs have different target branches.");
    }
    let target = roots.into_iter().next().unwrap();
    git(dir, &["check-ref-format", &format!("refs/heads/{target}")])?;
    revision(dir, &crate::chat_tree::tip_of(dir, target))
}

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn current(dir: &Path, jobs: &[&Job]) -> Result {
    for j in jobs {
        let p = pull(j).ok_or("Missing PR.")?;
        if revision(dir, &p.head)? != p.head {
            bail!("Missing the verified commit of {}.", j.id);
        }
        let local = revision(dir, &format!("refs/heads/{}", p.branch)).ok();
        let observed = crate::pulls::observed(&dir.to_string_lossy(), p.number, &p.repo);
        if local.as_ref().is_some_and(|h| h != &p.head)
            || observed.as_ref().is_some_and(|v| {
                v["head"] != p.head || v["base"] != p.base || v["state"] == "closed"
            })
            || (local.is_none() && observed.is_none())
        {
            bail!("Refresh the revision of {} before combining.", j.id);
        }
    }
    Ok(())
}

// random_hex takes 64-bit rounds. Keep room for Git metadata under MAX_PATH.
fn scratch_name() -> String { format!("fr-c-{}", paths::random_hex(2)) }

#[test]
fn short_scratch_name_leaves_space_for_windows_git_paths() {
    assert!(scratch_name().len() <= 40);
    assert_ne!(scratch_name(), scratch_name());
}

pub(super) fn check(dir: &Path, onto: &str, jobs: &[&Job]) -> Result<Value> {
    current(dir, jobs)?;
    let path = env::temp_dir().join(scratch_name());
    fs::create_dir(&path).map_err(|e| e.to_string())?;
    let scratch = Scratch(path);
    let dest = &scratch.0;
    git(
        dir,
        &[
            "clone",
            "--quiet",
            "--no-checkout",
            "--shared",
            "--",
            ".",
            dest.to_str().ok_or("Invalid temporary path.")?,
        ],
    )?;
    git(dest, &["checkout", "--quiet", "--detach", onto])?;
    for j in jobs {
        let p = pull(j).ok_or("Missing PR.")?;
        git(
            dest,
            &[
                "-c",
                "user.name=Fridae",
                "-c",
                "user.email=verify@example.invalid",
                "merge",
                "--no-edit",
                "--no-gpg-sign",
                &p.head,
            ],
        )
        .map_err(|e| format!("Could not combine {} (#{}): {e}", j.id, p.number))?;
    }
    let tree = git(dest, &["rev-parse", "HEAD^{tree}"])?;
    let files = git(dest, &["diff", "--name-only", onto, "HEAD", "--"])?;
    let tests = verify::commands(
        dir,
        dest,
        &files.lines().map(String::from).collect::<Vec<_>>(),
    );
    if tests.is_empty() {
        bail!("No combined test found. Add a project Verify script.");
    }
    for cmd in &tests {
        let result = crate::task_queue::run_verify_cmd(dest, cmd, 900);
        if !result.passed {
            bail!(
                "Verification failed: {}",
                clamp_chars(&crate::compact::mask(&result.output_tail), 500)
            );
        }
        if !git(dest, &["status", "--porcelain"])?.is_empty()
            || git(dest, &["rev-parse", "HEAD^{tree}"])? != tree
        {
            bail!("Files changed during the combined check.");
        }
    }
    current(dir, jobs)?;
    if base(dir, jobs)? != onto {
        bail!("Base changed during verification.");
    }
    Ok(json!({"state":"passed","tree":tree,"commands":crate::compact::mask(&tests.join(" && "))}))
}

// A restart loses the runner. A new base or a new branch tip invalidates a pass
// even if no job has reported a change to the manager yet.
pub(super) fn evidence(m: &Manager, request: &str) -> Option<Value> {
    let value = m.combined.get(request)?;
    if value["identity"] != identity(m, request) {
        return None;
    }
    if value["state"] == "testing" && !lock(&ACTIVE).contains(&(m.seat(), request.into())) {
        return Some(json!({"state":"interrupted","reason":"Request a fresh combined check."}));
    }
    if value["state"] == "passed" {
        let dir = Path::new(&m.project);
        let selected = selection(m, request, value.text("choice")).ok()?;
        if base(dir, &selected).as_deref() != Ok(value.text("base"))
            || current(dir, &selected).is_err()
        {
            return Some(
                json!({"state":"stale","reason":"Refresh the base and PR revisions, then check again."}),
            );
        }
    }
    Some(value.clone())
}

pub(super) fn groups(m: &Manager) -> Vec<Value> {
    let mut requests = BTreeMap::<&str, Vec<Value>>::new();
    for j in &m.jobs {
        if j.bill.request.is_empty() {
            continue;
        }
        let p = pull(j);
        if p.is_none() && !j.alternative {
            continue;
        }
        requests.entry(&j.bill.request).or_default().push(json!({
            "job":j.id, "title":j.title, "after":j.after, "alternative":j.alternative,
            "state":j.state, "review":clamp_chars(&j.note,240),
            "pull":p.map(|p|json!({"url":p.url,"number":p.number,"base":p.base,"branch":p.branch,
                "head":p.head,"checks":p.result,"diff":p.diff}))
        }));
    }
    requests
        .into_iter()
        .filter(|(_, jobs)| jobs.len() > 1)
        .map(|(request, jobs)| {
            let evidence = evidence(m, request);
            json!({"request":request,"jobs":jobs,"combined":evidence})
        })
        .collect()
}

// Reserve a single run per request. Stale replies cannot replace newer evidence.
static ACTIVE: LazyLock<Mutex<HashSet<(String, String)>>> = LazyLock::new(Default::default);
struct Active((String, String));
impl Drop for Active {
    fn drop(&mut self) {
        lock(&ACTIVE).remove(&self.0);
    }
}

pub(crate) fn start(seat: &str, job: &str, choice: &str, automatic: bool) -> Result<Value> {
    let m = of_project(seat).ok_or("No manager.")?;
    let req = m
        .jobs
        .iter()
        .find(|j| j.id == job)
        .map(|j| j.bill.request.clone())
        .nonempty()
        .ok_or("Missing request.")?;
    let selected = selection(&m, &req, choice)?;
    let ids: Vec<_> = selected.iter().map(|j| j.id.clone()).collect();
    let key = identity(&m, &req);
    if automatic
        && let Some(saved) = evidence(&m, &req)
        && matches!(saved.text("state"), "passed" | "testing" | "failed")
    {
        return Ok(saved);
    }
    let tag = (seat.to_string(), req.clone());
    if !lock(&ACTIVE).insert(tag.clone()) {
        return Ok(json!({"state":"testing"}));
    }
    let guard = Active(tag);
    let (seat, choice) = (seat.to_string(), choice.to_string());
    let pending = json!({"state":"testing","identity":key,"jobs":ids,"choice":choice});
    if change(&seat, |m| {
        if identity(m, &req) != key {
            return false;
        }
        m.combined.insert(req.clone(), pending.clone());
        true
    }) != Some(true)
    {
        bail!("The jobs changed. Read overview again.");
    }
    thread::spawn(move || {
        let _guard = guard;
        let dir = Path::new(&m.project);
        let mut onto = String::new();
        let mut result = selection(&m, &req, &choice)
            .and_then(|parts| {
                onto = base(dir, &parts)?;
                check(dir, &onto, &parts)
            })
            .unwrap_or_else(|e| json!({"state":"failed","reason":e}));
        result["base"] = json!(onto);
        result["identity"] = json!(key);
        result["jobs"] = json!(ids);
        result["choice"] = json!(choice);
        result["at"] = json!(paths::now_secs());
        if change(&seat, |m| {
            if identity(m, &req) != key {
                return false;
            }
            // wake_in sends only fresh job reports. A note by itself waits for the
            // next user turn and may never reach a resting lead.
            if let Some(j) = m.jobs.iter_mut().find(|j| Some(&j.id) == ids.first()) {
                j.news = true;
                j.told = false;
            }
            m.combined.insert(req.clone(), result);
            true
        }) == Some(true)
        {
            wake(&seat);
        } else if automatic {
            // A second worker finished while the previous combination was running.
            drop(_guard);
            if let Some(first) = ids.first() {
                let _ = start(&seat, first, "", true);
            }
        }
    });
    Ok(pending)
}
