//! Sending one prompt to several models at once, each in its own chat and its own Git worktree, as in T3 Code:
//! the page sends `/api/multi-send` with the project, the prompt and 2 to 6 targets. Every target becomes a new chat
//! with `want_tree(true)`, so its first message makes a worktree and branch of its own; the chats start together,
//! each with a name made from the prompt and its model so they are easy to tell apart in the sidebar.
//!
//! Planning (validation, prompt text, titles, flags) is kept separate from launching, so the rules can be tested
//! without starting any AI, and the whole request is idempotent through `orchestrator::RECEIPTS`.

use std::{collections::HashSet, path::Path, sync::Arc, thread};

use serde_json::{Value, json};

use crate::{agents, orchestrator::CommandReceipts, paths, projects};

const MIN_TARGETS: usize = 2;
const MAX_TARGETS: usize = 6;
const PREFIX_CHARS: usize = 28;
const TITLE_CHARS: usize = 60;
const ATTACHMENT_ONLY_PROMPT: &str = "Look at what I attached.";

#[derive(Clone, Debug, PartialEq)]
struct TargetSpec {
    ai: String,
    model: Option<String>,
    effort: Option<String>,
    account: Option<String>,
    label: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Launch {
    pub ai: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub account: Option<String>,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Plan {
    pub method: String,
    pub project: String,
    pub text: String,
    pub attachments: Vec<String>,
    pub targets: Vec<Launch>,
    pub self_test: bool,
    pub gemini_mode: bool,
    pub client_request_id: Option<String>,
}

fn err_json(why: impl AsRef<str>) -> Value {
    json!({ "ok": false, "error": why.as_ref() })
}

fn text_field(obj: &Value, key: &str) -> Option<String> {
    obj[key]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn flag_alias(body: &Value, primary: &str, legacy: &str) -> bool {
    body[primary]
        .as_bool()
        .or_else(|| body[legacy].as_bool())
        .unwrap_or(false)
}

fn ai_title(ai: &str) -> String {
    let mut chars = ai.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

fn model_label(spec: &TargetSpec) -> String {
    spec.label
        .clone()
        .or_else(|| spec.model.clone())
        .unwrap_or_else(|| ai_title(&spec.ai))
}

fn truncate_chars(text: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// The first line of the prompt, whitespace tidied, cut to a short readable prefix.
fn prompt_prefix(text: &str) -> String {
    let first = text.lines().next().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
    if first.is_empty() {
        return "New chat".into();
    }
    truncate_chars(&first, PREFIX_CHARS)
}

/// A title per target: short prompt prefix · model label. Duplicate labels gain their provider in brackets, and
/// any remaining collision gains a number, so the chats are always distinguishable in the sidebar.
fn build_titles(specs: &[TargetSpec], text: &str) -> Vec<String> {
    let prefix = prompt_prefix(text);
    let labels: Vec<String> = specs.iter().map(model_label).collect();
    let lowered: Vec<String> = labels.iter().map(|l| l.to_lowercase()).collect();
    let mut used: HashSet<String> = HashSet::new();
    specs
        .iter()
        .enumerate()
        .map(|(i, spec)| {
            let repeated = lowered.iter().filter(|l| **l == lowered[i]).count() > 1;
            let label = if repeated {
                format!("{} ({})", labels[i], ai_title(&spec.ai))
            } else {
                labels[i].clone()
            };
            let base = format!("{prefix} · {label}");
            let mut title = truncate_chars(&base, TITLE_CHARS);
            let mut n = 2;
            while !used.insert(title.to_lowercase()) {
                let suffix = format!(" ({n})");
                let trimmed = truncate_chars(&base, TITLE_CHARS.saturating_sub(suffix.chars().count()));
                title = format!("{trimmed}{suffix}");
                n += 1;
            }
            title
        })
        .collect()
}

/// Validate a request and turn it into a launch plan, or return a friendly reason it cannot run.
pub(crate) fn plan(body: &Value) -> Result<Plan, String> {
    let project = text_field(body, "project").ok_or_else(|| "Choose a project folder first.".to_string())?;
    if !Path::new(&project).is_dir() {
        return Err("That folder does not exist.".into());
    }
    let choice=text_field(body,"method").unwrap_or_else(crate::extensions::method);
    let method=crate::jj::choose(Path::new(&project),&choice)?.to_string();

    let raw_text = body["text"].as_str().unwrap_or("").trim().to_string();
    let attachments: Vec<String> = body["attachments"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if raw_text.is_empty() && attachments.is_empty() {
        return Err("Write a message first, or attach a file.".into());
    }
    let text = if raw_text.is_empty() { ATTACHMENT_ONLY_PROMPT.to_string() } else { raw_text };

    let raw_targets = body["targets"].as_array().ok_or_else(|| "Choose at least 2 models to compare.".to_string())?;
    if raw_targets.len() < MIN_TARGETS {
        return Err("Choose at least 2 models to compare.".into());
    }
    if raw_targets.len() > MAX_TARGETS {
        return Err("Choose up to 6 models at once.".into());
    }
    let mut specs = Vec::with_capacity(raw_targets.len());
    for (i, target) in raw_targets.iter().enumerate() {
        if !target.is_object() {
            return Err(format!("Model {} is not valid.", i + 1));
        }
        let ai = target["ai"].as_str().unwrap_or("").trim().to_ascii_lowercase();
        if ai.is_empty() {
            return Err(format!("Model {} needs an AI.", i + 1));
        }
        if !paths::AIS.contains(&ai.as_str()) {
            return Err(format!("Unknown AI: {ai}"));
        }
        specs.push(TargetSpec {
            ai,
            model: text_field(target, "model"),
            effort: text_field(target, "effort"),
            account: text_field(target, "account"),
            label: text_field(target, "label"),
        });
    }

    let titles = build_titles(&specs, &text);
    let targets = specs
        .into_iter()
        .zip(titles)
        .map(|(spec, title)| Launch { ai: spec.ai, model: spec.model, effort: spec.effort, account: spec.account, title })
        .collect();

    Ok(Plan {
        method,
        project,
        text,
        attachments,
        targets,
        self_test: flag_alias(body, "self_test", "selftest"),
        gemini_mode: flag_alias(body, "gemini_mode", "gemini"),
        client_request_id: text_field(body, "client_request_id"),
    })
}

pub fn handle(body: &Value) -> Value {
    handle_with(body, &crate::orchestrator::RECEIPTS, execute)
}

/// Validate, apply the idempotency receipt, and launch through `launch`. Kept generic so tests can check retry,
/// conflict and validation behaviour without starting real chats.
pub(crate) fn handle_with<F>(body: &Value, receipts: &CommandReceipts, launch: F) -> Value
where
    F: FnOnce(&Plan) -> Value,
{
    let plan = match plan(body) {
        Ok(plan) => plan,
        Err(why) => return err_json(why),
    };
    let mut launch = Some(launch);
    receipts.check_or_record(plan.client_request_id.as_deref(), &plan.project, "multi-send", || {
        let run = launch.take().expect("launch runs once");
        run(&plan)
    })
}

fn abort_created(prepared: &[(Arc<agents::Agent>, agents::Ask, Launch, String)]) {
    for (agent, ..) in prepared {
        agents::remove_agent(&agent.id);
    }
}

/// Create one chat per target, each in a worktree of its own, then start all of them together.
fn execute(plan: &Plan) -> Value {
    let project = projects::add(&plan.project, None)
        .ok()
        .and_then(|p| p["path"].as_str().filter(|s| !s.is_empty()).map(str::to_string))
        .unwrap_or_else(|| plan.project.clone());

    let mut prepared: Vec<(Arc<agents::Agent>, agents::Ask, Launch, String)> = Vec::with_capacity(plan.targets.len());
    for target in &plan.targets {
        let Some(agent) = agents::new_agent(Some(&target.ai)) else {
            abort_created(&prepared);
            return err_json(format!("Could not start a chat for {}.", ai_title(&target.ai)));
        };
        if !agent.set_project(&project) {
            agents::remove_agent(&agent.id);
            abort_created(&prepared);
            return err_json(format!("Could not open the project for {}.", ai_title(&target.ai)));
        }
        if let Err(why) = agent.want_workspace(true,Some(&plan.method)) {
            agents::remove_agent(&agent.id);
            abort_created(&prepared);
            return err_json(why);
        }
        if let Some(account) = target.account.as_deref() {
            let _ = agent.pick_account(account);
        }
        let _ = agent.rename(&target.title);
        let name = agent.name();
        let ask = agents::Ask {
            selftest: plan.self_test,
            gemini: plan.gemini_mode,
            autopilot: true,
            full: true,
            model: target.model.clone(),
            effort: target.effort.clone(),
            attachments: plan.attachments.clone(),
            ..Default::default()
        };
        prepared.push((agent, ask, target.clone(), name));
    }

    let mut chats = Vec::with_capacity(prepared.len());
    for (agent, ask, target, name) in prepared {
        let id = agent.id.clone();
        let text = plan.text.clone();
        let model = target.model.clone().unwrap_or_default();
        thread::spawn(move || agent.ask(&text, &ask));
        chats.push(json!({ "id": id, "name": name, "ai": target.ai, "model": model }));
    }
    json!({ "ok": true, "chats": chats })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::Cell,
        fs,
        path::PathBuf,
    };

    const TWO: [(&str, Option<&str>, Option<&str>); 2] = [
        ("claude", Some("opus"), Some("Opus")),
        ("opencode", Some("opencode-go/deepseek-v4.1-flash"), Some("DeepSeek 4.1 Flash")),
    ];

    fn git(dir: &Path, args: &[&str]) {
        let (ok, out) = projects::git_in(dir, args);
        assert!(ok, "git {args:?}: {out}");
    }

    /// A git repository with one commit, so chat_tree::refusal accepts it.
    fn repo(name: &str) -> PathBuf {
        let dir = paths::test_dir(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        git(&dir, &["config", "core.autocrlf", "false"]);
        fs::write(dir.join("README.md"), "hello\n").unwrap();
        git(&dir, &["add", "-A"]);
        git(&dir, &["-c", "user.name=Test", "-c", "user.email=test@localhost", "commit", "-q", "-m", "First"]);
        dir
    }

    fn body(project: &str, targets: Value) -> Value {
        json!({
            "project": project,
            "text": "Fix the shop menu so prices fit on phones",
            "attachments": [],
            "targets": targets,
            "self_test": true,
            "gemini_mode": false,
            "client_request_id": "req-multi",
        })
    }

    fn two_targets() -> Value {
        json!([
            { "ai": "claude", "model": "opus", "effort": "high", "label": "Opus" },
            { "ai": "opencode", "model": "opencode-go/deepseek-v4.1-flash", "label": "DeepSeek 4.1 Flash" },
        ])
    }

    #[test]
    fn rejects_fewer_than_two_or_more_than_six_targets() {
        let dir = repo("multi-send-count");
        let project = dir.display().to_string();
        let one = json!([{ "ai": "claude", "model": "opus" }]);
        let err = plan(&body(&project, one)).unwrap_err();
        assert!(err.contains("at least 2"), "{err}");

        let seven: Vec<Value> = (0..7).map(|i| json!({ "ai": "claude", "model": format!("m{i}") })).collect();
        let err = plan(&body(&project, Value::Array(seven))).unwrap_err();
        assert!(err.contains("up to 6"), "{err}");

        let six: Vec<Value> = (0..6).map(|i| json!({ "ai": "claude", "model": format!("m{i}") })).collect();
        let ok = plan(&body(&project, Value::Array(six))).unwrap();
        assert_eq!(ok.targets.len(), 6);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_empty_prompt_without_attachments_and_uses_the_attachment_prompt_otherwise() {
        let dir = repo("multi-send-empty");
        let project = dir.display().to_string();
        let mut req = body(&project, two_targets());
        req["text"] = json!("   ");
        let err = plan(&req).unwrap_err();
        assert!(err.contains("Write a message"), "{err}");

        req["attachments"] = json!(["att1.png"]);
        req["self_test"] = json!(true);
        req["gemini_mode"] = json!(true);
        let ok = plan(&req).unwrap();
        assert_eq!(ok.text, "Look at what I attached.");
        assert_eq!(ok.attachments, vec!["att1.png".to_string()]);
        assert!(ok.self_test && ok.gemini_mode);

        // Legacy flag names from /api/send are accepted too.
        req["self_test"] = json!(null);
        req["gemini_mode"] = json!(null);
        req["selftest"] = json!(true);
        req["gemini"] = json!(true);
        let legacy = plan(&req).unwrap();
        assert!(legacy.self_test && legacy.gemini_mode);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_non_git_folder_and_missing_folder() {
        let dir = paths::test_dir("multi-send-not-git");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let err = plan(&body(&dir.display().to_string(), two_targets())).unwrap_err();
        assert!(err.to_lowercase().contains("git"), "{err}");

        let missing = dir.join("does-not-exist").display().to_string();
        let err = plan(&body(&missing, two_targets())).unwrap_err();
        assert!(err.contains("does not exist"), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn builds_distinct_titles_with_model_labels_cleanly() {
        let specs = vec![
            TargetSpec { ai: "claude".into(), model: Some("opus".into()), effort: None, account: None, label: Some("Opus".into()) },
            TargetSpec { ai: "opencode".into(), model: Some("opencode-go/deepseek-v4.1-flash".into()), effort: None, account: None, label: Some("DeepSeek 4.1 Flash".into()) },
        ];
        let titles = build_titles(&specs, "Fix the shop menu so prices fit on phones\nSecond line ignored");
        assert_eq!(titles.len(), 2);
        assert!(titles[0].starts_with("Fix the shop menu"), "{}", titles[0]);
        assert!(!titles[0].contains("Second line"), "{}", titles[0]);
        assert!(titles[0].ends_with(" · Opus"), "{}", titles[0]);
        assert!(titles[1].ends_with(" · DeepSeek 4.1 Flash"), "{}", titles[1]);
        assert_ne!(titles[0], titles[1]);

        // Labels reused across providers gain the provider, so they still tell the chats apart.
        let same = vec![
            TargetSpec { ai: "claude".into(), model: Some("sonnet".into()), effort: None, account: None, label: Some("Sonnet".into()) },
            TargetSpec { ai: "cursor".into(), model: Some("sonnet".into()), effort: None, account: None, label: Some("Sonnet".into()) },
        ];
        let titles = build_titles(&same, "Fix the shop menu");
        assert_eq!(titles[0], "Fix the shop menu · Sonnet (Claude)");
        assert_eq!(titles[1], "Fix the shop menu · Sonnet (Cursor)");

        // Without a label: the model, else the capitalised AI name.
        let fallback = vec![
            TargetSpec { ai: "claude".into(), model: Some("sonnet".into()), effort: None, account: None, label: None },
            TargetSpec { ai: "opencode".into(), model: None, effort: None, account: None, label: None },
        ];
        let titles = build_titles(&fallback, "Fix the shop menu");
        assert_eq!(titles[0], "Fix the shop menu · sonnet");
        assert_eq!(titles[1], "Fix the shop menu · Opencode");
    }

    #[test]
    fn validates_idempotency_key_handling() {
        let one = repo("multi-send-idem-one");
        let two = repo("multi-send-idem-two");
        let (p1, p2) = (one.display().to_string(), two.display().to_string());
        let store = CommandReceipts::new();
        let launches = Cell::new(0usize);
        let launch = |_: &Plan| {
            launches.set(launches.get() + 1);
            json!({ "ok": true, "chats": [{ "id": "c1" }, { "id": "c2" }] })
        };
        let req = body(&p1, two_targets());
        let first = handle_with(&req, &store, launch);
        assert_eq!(first["ok"], json!(true));
        assert_eq!(first["chats"].as_array().unwrap().len(), 2);
        assert_eq!(launches.get(), 1);

        // A retry with the same request id returns the stored reply without launching again.
        let again = handle_with(&req, &store, |_: &Plan| {
            launches.set(launches.get() + 1);
            json!({ "ok": true, "chats": [] })
        });
        assert_eq!(again["ok"], json!(true));
        assert_eq!(again["deduplicated"], json!(true));
        assert_eq!(launches.get(), 1);

        // Reusing the id for another project is refused.
        let other = handle_with(&body(&p2, two_targets()), &store, |_: &Plan| {
            launches.set(launches.get() + 1);
            json!({ "ok": true, "chats": [] })
        });
        assert_eq!(other["ok"], json!(false));
        assert_eq!(other["conflict"], json!(true));
        assert_eq!(launches.get(), 1);

        // Without an id there is no receipt and each call runs.
        let mut plain = body(&p1, two_targets());
        plain["client_request_id"] = json!("");
        handle_with(&plain, &store, |_: &Plan| { launches.set(launches.get() + 1); json!({ "ok": true }) });
        handle_with(&plain, &store, |_: &Plan| { launches.set(launches.get() + 1); json!({ "ok": true }) });
        assert_eq!(launches.get(), 3);
        let _ = fs::remove_dir_all(&one);
        let _ = fs::remove_dir_all(&two);
    }
}
