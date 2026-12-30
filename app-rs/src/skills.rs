//! Explicit skill catalog, imports and user decisions.

use crate::prelude::*;

const CLI_LIMIT: Duration = secs(120);
const CHOICES: [&str; 4] = ["keep", "replace", "merge", "keep_both"];
const ADVICE: [&str; 3] = ["keep", "replace", "merge"];
pub const APP_SKILL: &str = "That is one of Fridae's own skills.";
pub const SORTED_KEY: &str = "knowledge_sorted";

fn canonical_project(project: Option<&str>) -> Option<String> {
    let raw = project?.trim();
    if raw.is_empty() { return None; }
    let git_file = Path::new(raw).join(".git");
    if git_file.is_file()
        && let Ok(txt) = fs::read_to_string(&git_file)
        && let Some(dir) = txt.lines().next().and_then(|l| l.strip_prefix("gitdir:"))
    {
        let dir = PathBuf::from(dir.trim());
        let resolved = if dir.is_absolute() { dir } else { Path::new(raw).join(dir) };
        let s = resolved.to_string_lossy();
        let norm = s.replace('\\', "/");
        if let Some(at) = norm.find("/.git/worktrees/")
            && Path::new(&s[..at]).is_dir()
        {
            return Some(s[..at].to_string());
        }
    }
    Some(raw.to_string())
}

/// The project as the skill lists see it. It only matters through skills of its own: a chat in a project without any
/// is offered what a chat in no project is, so one list serves them all.
fn listed_project(project: Option<&str>) -> Option<String> {
    canonical_project(project).filter(|p| [".claude/skills", ".agents/skills"].iter().any(|own| Path::new(p).join(own).is_dir()))
}

fn command(args: &[&str]) -> Command {
    match &PATHS.cli_exe {
        Some(_) => {
            let mut all = vec!["skills"];
            all.extend_from_slice(args);
            paths::cli(&all)
        }
        None => {
            let mut c = Command::new(paths::python());
            c.arg(PATHS.kit.join("python/rbxskills.py")).arg("skills").args(args);
            paths::quiet(&mut c);
            c
        }
    }
}

fn run(cmd: Command, limit: Duration) -> Option<String> { run_fed(cmd, limit, None) }

fn run_fed(mut cmd: Command, limit: Duration, input: Option<String>) -> Option<String> {
    cmd.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = cmd.start().ok()?;
    if let (Some(mut pipe), Some(input)) = (child.stdin.take(), input) {
        let _ = io::Write::write_all(&mut pipe, input.as_bytes());
    }
    let mut stdout = child.stdout.take()?;
    let reader = thread::spawn(move || {
        let mut out = String::new();
        io::Read::read_to_string(&mut stdout, &mut out).ok().map(|_| out)
    });
    let ended = paths::wait_by(&mut child, Instant::now() + limit, || false)?;
    if ended.success() { reader.join().ok().flatten() } else { None }
}


/// Read names on request. No start-up scan, scoring, warming or automatic imports.
pub fn names(project: Option<&str>) -> Vec<Value> {
    let project = listed_project(project);
    let list = cli_json(&["index", "--json", "--no-import", "--project", project.as_deref().unwrap_or("")]);
    list.as_ref().and_then(Value::as_array).into_iter().flatten().filter(|e| !e.text("id").is_empty())
        .map(|e| json!({"id": e["id"], "description": e["description"], "applies": e["applies"], "native": e["claude_native"] == true}))
        .collect()
}

pub fn skill_loads(tool: &str, input: &Value) -> Vec<String> {
    let short = tool.rsplit("__").next().unwrap_or(tool);
    let (one, many) = if short.ends_with("rbx_skill") {
        let has_name = !input["name"].is_null() || !input["names"].is_null();
        let action = input.str("action").map(|a| a.trim().to_lowercase()).unwrap_or_else(|| if has_name { "load".into() } else { String::new() });
        if action != "load" { return Vec::new(); }
        ("name", "names")
    } else if short.ends_with("rbx_guide") {
        ("topic", "topics")
    } else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let names = input[one].as_str().into_iter().chain(input[many].as_array().into_iter().flatten().filter_map(Value::as_str));
    for n in names.map(|n| n.trim().trim_start_matches('/').to_lowercase()).nonempty() {
        if !out.contains(&n) { out.push(n); }
    }
    out
}

#[cfg(test)]
type StandInCli = Box<dyn Fn(&[String]) -> Option<String>>;
#[cfg(test)]
thread_local! {
    static CLI: std::cell::RefCell<Option<StandInCli>> = const { std::cell::RefCell::new(None) };
}

fn cli(args: &[&str]) -> Option<String> {
    #[cfg(test)]
    return CLI.with(|c| c.borrow().as_ref().and_then(|f| f(&args.iter().map(|a| (*a).to_string()).collect::<Vec<_>>())));
    #[cfg(not(test))]
    run(command(args), CLI_LIMIT)
}

fn cli_json(args: &[&str]) -> Option<Value> { parse_json(cli(args)?.trim()) }
fn refusal(why: &str) -> Value { err_json(why) }

pub fn api_get() -> Value {
    let (skills, pending) = (cli_json(&["index", "--json"]), cli_json(&["pending", "--json"]));
    let sorted = paths::load_config_arc().get(SORTED_KEY).cloned().unwrap_or(Value::Null);
    let left = crate::categories::left(&PATHS.home);
    match (skills, pending) {
        (Some(s), Some(p)) => json!({"skills": s, "pending": p, "sorted": sorted, "left": left}),
        (s, p) => json!({"skills": s.unwrap_or(json!([])), "pending": p.unwrap_or(json!([])), "sorted": sorted, "left": left, "error": "The skills could not be read."}),
    }
}

pub fn api_post(body: &Value) -> Value {
    match body.text("action") {
        "decide" => decide(body.text("id"), body.text("choice"), body.text("merged")),
        "accept_all" => accept_all(),
        "check_notes" => check_notes(),
        "sorted_seen" => { paths::update_config(|c| { c.remove(SORTED_KEY); }); json!({"ok": true}) }
        "import" => match cli_json(&["import"]) {
            Some(found) => json!({"ok": true, "import": found}),
            None => refusal("The import could not run."),
        },
        _ => refusal("Unknown action."),
    }
}

fn changes_app_skill(dec: &Value, choice: &str, index: &Value) -> bool {
    if !matches!(choice, "replace" | "merge") || dec["kind"] == "note" { return false; }
    let (a, a_dir) = (dec.text("a"), dec.text("a_dir"));
    index.as_array().into_iter().flatten().filter(|s| s["owner"] == "app").any(|s| {
        (!a_dir.is_empty() && s.str("dir") == Some(a_dir)) || (!a.is_empty() && s.str("id").is_some_and(|id| id.eq_ignore_ascii_case(a)))
    })
}

fn open_decisions() -> Option<Vec<Value>> { cli_json(&["pending", "--json"]).and_then(|v| v.as_array().cloned()) }

fn decide(id: &str, choice: &str, merged: &str) -> Value {
    if !CHOICES.contains(&choice) { return refusal("Choose keep, replace, merge or keep_both."); }
    if choice == "merge" && merged.trim().is_empty() { return refusal("A merge needs the merged SKILL.md."); }
    let Some(open) = open_decisions() else { return refusal("The decisions could not be read.") };
    let Some(dec) = open.iter().find(|d| !id.is_empty() && d.str("id") == Some(id)) else {
        return refusal(&format!("No open decision '{id}'."));
    };
    if matches!(choice, "replace" | "merge") {
        let Some(index) = cli_json(&["index", "--json"]) else { return refusal("The skills could not be read.") };
        if changes_app_skill(dec, choice, &index) { return refusal(APP_SKILL); }
    }
    settle(id, choice, merged)
}

fn write_temp_work(prefix: &str, ext: &str, content: &str) -> Option<PathBuf> {
    let file = paths::work("skills").join(format!("{prefix}-{}.{ext}", paths::random_hex(1)));
    let _ = fs::create_dir_all(file.parent().unwrap_or(Path::new(".")));
    fs::write(&file, content).ok().map(|()| file)
}

fn settle(id: &str, choice: &str, merged: &str) -> Value {
    let file = if choice == "merge" {
        match write_temp_work("merged", "md", merged) {
            Some(f) => Some(f),
            None => return refusal("The merged SKILL.md could not be saved."),
        }
    } else {
        None
    };
    let path = file.as_ref().map(|f| f.shown()).unwrap_or_default();
    let mut args = vec!["decide", id, choice, "--json"];
    if file.is_some() { args.extend_from_slice(&["--merged-file", &path]); }
    let out = cli_json(&args).unwrap_or_else(|| refusal("The decision could not be saved."));
    if let Some(f) = file { let _ = fs::remove_file(f); }
    out
}

fn accept_all() -> Value {
    let Some(open) = open_decisions() else { return refusal("The decisions could not be read.") };
    let choice_of = |d: &Value| d["recommendation"].str("choice").filter(|c| ADVICE.contains(c)).owned();
    let index = open.iter().filter_map(choice_of).any(|c| c != "keep").then(|| cli_json(&["index", "--json"])).flatten().unwrap_or(Value::Null);
    let (mut done, mut failed) = (Vec::new(), Vec::new());
    for d in &open {
        let (Some(choice), Some(id)) = (choice_of(d), d.str("id")) else { continue };
        if choice != "keep" && (index.is_null() || changes_app_skill(d, &choice, &index)) {
            failed.push(json!({"id": id, "error": if index.is_null() { "The skills could not be read." } else { APP_SKILL }}));
            continue;
        }
        let out = settle(id, &choice, d["recommendation"].text("merged"));
        if out["ok"] == true {
            done.push(id.to_string());
        } else {
            failed.push(json!({"id": id, "error": out.str("error").unwrap_or("It could not be settled.")}));
        }
    }
    json!({"ok": true, "done": done, "failed": failed})
}

static CHECKING: AtomicBool = AtomicBool::new(false);

fn upkeep_cli() -> Option<Value> {
    let args = ["upkeep", "--decisions", "--json"];
    #[cfg(test)]
    let out = CLI.with(|c| c.borrow().as_ref().and_then(|f| f(&args.iter().map(|a| (*a).to_string()).collect::<Vec<_>>())));
    #[cfg(not(test))]
    let out = run(paths::cli(&args), CLI_LIMIT);
    parse_json(out?.trim())
}

fn check_notes() -> Value {
    if CHECKING.replace(true) { return refusal("Your notes are being checked already."); }
    let out = { let _lowers = paths::Lowers(&CHECKING); upkeep_cli() };
    let Some(v) = out.filter(|v| v["decisions"].is_object()) else { return refusal("Your notes could not be checked.") };
    json!({"ok": true, "notes": v["decisions"], "checked": v["notes"]})
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::cell::RefCell;
    use std::rc::Rc;

    /// The `rbx skills` calls a test makes, answered by `answer` (no test runs the real CLI).
    fn calls(answer: impl Fn(&[String]) -> Option<String> + 'static) -> Rc<RefCell<Vec<Vec<String>>>> {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        CLI.with(|c| *c.borrow_mut() = Some(Box::new(move |args: &[String]| {
            log.borrow_mut().push(args.to_vec());
            answer(args)
        })));
        seen
    }

    fn decided(seen: &Rc<RefCell<Vec<Vec<String>>>>) -> Vec<Vec<String>> {
        seen.borrow().iter().filter(|a| a[0] == "decide").cloned().collect()
    }

    const CRITIC: &str = "/kit/vault/Fridae/Skills/critic";

    fn pending_on_critic(rec: Value) -> String {
        json!([{"id": "d1", "kind": "skill", "a": "critic", "b": "critic", "a_dir": CRITIC, "b_dir": "/lib/.incoming/critic",
                "state": "open", "recommendation": rec}])
        .to_string()
    }

    fn index() -> String {
        json!([{"id": "critic", "name": "critic", "owner": "app", "origin": "app", "dir": CRITIC},
               {"id": "notes", "name": "notes", "owner": "user", "origin": "user", "dir": "/lib/notes"}])
        .to_string()
    }

    #[test]
    fn decide_route_refuses_app_skill() {
        let seen = calls(|args| match args[0].as_str() {
            "pending" => Some(pending_on_critic(Value::Null)),
            "index" => Some(index()),
            _ => Some(json!({"ok": true, "decision": {"id": "d1", "state": "done"}}).to_string()),
        });
        for choice in ["replace", "merge"] {
            let out = api_post(&json!({"action": "decide", "id": "d1", "choice": choice, "merged": "---\nname: critic\n---\nMine."}));
            assert_eq!(out, json!({"ok": false, "error": "That is one of Fridae's own skills."}), "{choice}");
        }
        assert!(decided(&seen).is_empty(), "nothing was asked to change the app's skill");
        assert_eq!(api_post(&json!({"action": "decide", "id": "d1", "choice": "delete"}))["ok"], false);
        let out = api_post(&json!({"action": "decide", "id": "d1", "choice": "keep"}));
        assert_eq!(out["ok"], true);
        assert_eq!(decided(&seen), vec![vec!["decide".to_string(), "d1".into(), "keep".into(), "--json".into()]]);
    }

    #[test]
    fn decide_route_hands_a_merge_its_text() {
        let seen = Rc::new(RefCell::new(String::new()));
        let got = seen.clone();
        calls(move |args| match args[0].as_str() {
            "pending" => Some(json!([{"id": "d2", "a": "notes", "b": "notes", "a_dir": "/lib/notes", "b_dir": "/lib/.incoming/notes", "state": "open"}]).to_string()),
            "index" => Some(index()),
            _ => {
                let file = &args[args.iter().position(|a| a == "--merged-file").unwrap() + 1];
                *got.borrow_mut() = std::fs::read_to_string(file).unwrap();
                Some(json!({"ok": true, "decision": {"id": "d2"}}).to_string())
            }
        });
        assert_eq!(api_post(&json!({"action": "decide", "id": "d2", "choice": "merge"}))["ok"], false, "a merge needs its text");
        let out = api_post(&json!({"action": "decide", "id": "d2", "choice": "merge", "merged": "---\nname: notes\n---\nBoth."}));
        assert_eq!(out["ok"], true);
        assert_eq!(*seen.borrow(), "---\nname: notes\n---\nBoth.");
    }

    #[test]
    fn accept_all_applies_only_recommendations_with_a_choice() {
        let pending = json!([
            {"id": "k", "a": "notes", "a_dir": "/lib/notes", "state": "open", "recommendation": {"choice": "keep", "why": "x", "merged": ""}},
            {"id": "n", "a": "notes", "a_dir": "/lib/notes", "state": "open", "recommendation": {"choice": null, "why": "unsure"}},
            {"id": "w", "a": "notes", "a_dir": "/lib/notes", "state": "open", "recommendation": null},
            {"id": "c", "a": "critic", "a_dir": CRITIC, "state": "open", "recommendation": {"choice": "replace", "why": "x"}},
        ])
        .to_string();
        let seen = calls(move |args| match args[0].as_str() {
            "pending" => Some(pending.clone()),
            "index" => Some(index()),
            _ => Some(json!({"ok": true, "decision": {"id": args[1]}}).to_string()),
        });
        let out = api_post(&json!({"action": "accept_all"}));
        assert_eq!(out["ok"], true);
        assert_eq!(out["done"], json!(["k"]));
        assert_eq!(out["failed"][0]["id"], "c");
        assert_eq!(decided(&seen), vec![vec!["decide".to_string(), "k".into(), "keep".into(), "--json".into()]]);
    }

    #[test]
    fn get_and_import_answer_from_the_cli() {
        calls(|args| match args[0].as_str() {
            "pending" => Some(pending_on_critic(Value::Null)),
            "index" => Some(index()),
            "import" => Some(json!({"added": ["a"], "linked": [], "refreshed": [], "pending": []}).to_string()),
            _ => None,
        });
        let got = api_get();
        assert_eq!((got["skills"][1]["id"].as_str(), got["pending"][0]["id"].as_str()), (Some("notes"), Some("d1")));
        let out = api_post(&json!({"action": "import"}));
        assert_eq!((out["ok"].as_bool(), out["import"]["added"][0].as_str()), (Some(true), Some("a")));
        calls(|_| None);
        assert_eq!(api_post(&json!({"action": "import"}))["ok"], false);
        assert_eq!(api_post(&json!({"action": "nope"}))["ok"], false);
    }

    #[test]
    fn a_note_named_like_an_app_skill_is_not_one() {
        let pending = json!([{"id": "n", "kind": "note", "a": "critic", "b": "critic notes", "a_dir": "/home/notes/critic.md",
                              "b_dir": "/home/notes/critic notes.md", "state": "open", "recommendation": {"choice": "replace", "why": "x"}}]).to_string();
        let seen = calls(move |args| match args[0].as_str() {
            "pending" => Some(pending.clone()),
            "index" => Some(index()),
            _ => Some(json!({"ok": true, "decision": {"id": args[1]}}).to_string()),
        });
        let out = api_post(&json!({"action": "decide", "id": "n", "choice": "replace"}));
        assert_eq!(out["ok"], true, "{out}");
        assert_eq!(api_post(&json!({"action": "accept_all"}))["done"], json!(["n"]));
        assert_eq!(decided(&seen).len(), 2);
    }

    #[test]
    fn check_notes_runs_the_upkeep_with_decisions() {
        let seen = calls(|args| match args[0].as_str() {
            "upkeep" => Some(json!({"path": "/home/notes/upkeep/2026-11-24.md", "counts": {}, "notes": 4, "seconds": 0.1,
                                    "decisions": {"added": 2, "open": 3}}).to_string()),
            _ => None,
        });
        let out = api_post(&json!({"action": "check_notes"}));
        assert_eq!(out, json!({"ok": true, "notes": {"added": 2, "open": 3}, "checked": 4}));
        assert_eq!(seen.borrow()[0], vec!["upkeep".to_string(), "--decisions".into(), "--json".into()]);
        calls(|_| None);
        assert_eq!(api_post(&json!({"action": "check_notes"}))["ok"], false);
        CHECKING.store(true, Ordering::SeqCst);
        let busy = api_post(&json!({"action": "check_notes"}));
        CHECKING.store(false, Ordering::SeqCst);
        assert_eq!((busy["ok"].as_bool(), busy["error"].as_str()), (Some(false), Some("Your notes are being checked already.")));
    }

    #[test]
    fn accept_all_reports_a_merge_refused_as_stale() {
        let pending = json!([
            {"id": "ab", "kind": "note", "a": "A", "a_dir": "/n/A.md", "state": "open", "recommendation": {"choice": "merge", "why": "x", "merged": "A+B"}},
            {"id": "ac", "kind": "note", "a": "A", "a_dir": "/n/A.md", "state": "open", "recommendation": {"choice": "merge", "why": "x", "merged": "A+C"}},
        ])
        .to_string();
        let texts = Rc::new(RefCell::new(Vec::new()));
        let got = texts.clone();
        calls(move |args| match args[0].as_str() {
            "pending" => Some(pending.clone()),
            "index" => Some(index()),
            _ => {
                let file = &args[args.iter().position(|a| a == "--merged-file").unwrap() + 1];
                got.borrow_mut().push(std::fs::read_to_string(file).unwrap());
                Some(if args[1] == "ac" { json!({"ok": false, "error": "One of them changed since the suggestion; check them again."}) } else { json!({"ok": true}) }.to_string())
            }
        });
        let out = api_post(&json!({"action": "accept_all"}));
        assert_eq!(*texts.borrow(), vec!["A+B".to_string(), "A+C".into()], "each merge is handed its own recommendation's text");
        assert_eq!(out["done"], json!(["ab"]));
        assert_eq!(out["failed"], json!([{"id": "ac", "error": "One of them changed since the suggestion; check them again."}]));
    }

    #[test]
    fn the_sort_line_is_kept_until_seen() {
        paths::update_config(|c| {
            c.insert(SORTED_KEY.to_string(), json!({"message": "Sorted 3 skills and 2 notes into 2 categories.", "at": 1.0}));
        });
        CLI.with(|c| *c.borrow_mut() = Some(Box::new(|_: &[String]| Some("[]".to_string()))));
        assert_eq!(api_get()["sorted"]["message"], "Sorted 3 skills and 2 notes into 2 categories.");
        assert_eq!(api_post(&json!({"action": "sorted_seen"}))["ok"], true);
        assert!(api_get()["sorted"].is_null());
    }

    #[test]
    fn skill_loads_are_read_from_the_tool_calls() {
        assert_eq!(skill_loads("mcp__rbxkit__rbx_skill", &json!({"action": "load", "name": "Menu-Polish", "names": ["tax-notes"]})), vec!["menu-polish", "tax-notes"]);
        assert_eq!(skill_loads("rbxkit_rbx_skill", &json!({"name": "x"})), vec!["x"], "load is the default with a name");
        assert!(skill_loads("rbx_skill", &json!({"action": "search", "query": "x"})).is_empty());
        assert_eq!(skill_loads("rbx_guide", &json!({"topic": "workflow", "topics": ["critic"]})), vec!["workflow", "critic"]);
        assert!(skill_loads("Read", &json!({"name": "x"})).is_empty());
    }

    #[test]
    fn canonical_project_resolves_git_worktree_to_main_repo() {
        let base = crate::paths::test_dir("skills-wt");
        let _ = std::fs::remove_dir_all(&base);
        let main = base.join("repo");
        let wt_git = main.join(".git/worktrees/w1");
        let wt = base.join("w1");
        std::fs::create_dir_all(&wt_git).unwrap();
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", wt_git.display())).unwrap();

        assert_eq!(canonical_project(Some(wt.to_str().unwrap())), Some(main.to_string_lossy().into_owned()));
        assert_eq!(canonical_project(Some(main.to_str().unwrap())), Some(main.to_string_lossy().into_owned()));
    }
}
