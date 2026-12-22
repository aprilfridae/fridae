//! A swarm belongs to the calling lead. Worker chats retain their own Git checkout for review.
use super::{chat_chip, chats, cut, max_len, starts_threads, text, words};
use crate::agents::{self, Agent, Ask, Sender};
use crate::app_mcp::{
    Call, Failure, Hints, Outcome, ToolDef, access, fail, obj_schema, prop_enum, prop_int,
    prop_str_max, tool_def, uuid_v4,
};
use crate::chat_tree;
use serde_json::{Map, Value, json};
use std::{
    path::Path,
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

const MAX: usize = 8;
type Args = Map<String, Value>;

pub(super) fn definition() -> ToolDef {
    tool_def(
        "worktree_swarm",
        "Run isolated workers",
        "Run parallel coding tasks in independent Git worktrees or jj workspaces copied from your current checkout. Start with tasks and a unique clientRequestId (reuse only for retries). Wait with swarmId. Repeat only on a successful timeout (done=false, timedOut=true). Stop polling on errors. Check each status and report, inspect the folders, integrate selected changes and test. No automatic merge. Stop cancels unfinished workers and keeps edits.",
        schema,
        Hints::WRITE,
        starts_threads,
        |_| {
            words(
                "Run",
                "Running",
                "Ran",
                "worktree swarm",
                "ran",
                "swarm",
                "swarms",
            )
        },
        run,
    )
}
fn schema() -> Value {
    let task = obj_schema(
        &[
            ("title", prop_str_max(100, "Short task name")),
            ("message", prop_str_max(32000, "Complete independent brief")),
            ("modelSelection", chats::model_selection_prop()),
        ],
        &["title", "message"],
    );
    obj_schema(
        &[
            (
                "action",
                prop_enum(&["start", "status", "wait", "stop"], ""),
            ),
            (
                "tasks",
                json!({"type":"array","minItems":1,"maxItems":MAX,"items":task}),
            ),
            (
                "swarmId",
                prop_str_max(64, "From start, for status, wait and stop"),
            ),
            (
                "projectId",
                prop_str_max(
                    64,
                    "Start only. Registered project from project_list, required outside a project. Omit for your current checkout.",
                ),
            ),
            ("timeoutMs", prop_int(0, Some(60000), "Wait only")),
            (
                "clientRequestId",
                prop_str_max(256, "Start only. Reuse on retry."),
            ),
        ],
        &["action"],
    )
}

// Activity is saved and synced. Keep raw Git diagnostics, paths and task
// arguments in the private tool response, not the visible error card.
pub(in crate::app_mcp) fn failure_label(f: &Failure) -> &'static str {
    let message = f.message.as_str();
    if message.contains("no commits yet") {
        "Git needs a first commit before workers can start."
    } else if message.starts_with("Git or jj workspace unavailable") {
        "The project needs an available Git or jj workspace to start workers."
    } else if message.starts_with("Cannot safely copy") {
        "A file, link or nested repository blocked the isolated copy."
    } else if message.contains("changed during") {
        "The project changed while workers were being prepared. Retry when edits finish."
    } else if message.contains("Git conflicts") {
        "Resolve the Git conflicts before starting workers."
    } else if message.starts_with("Git could not") {
        "Git could not prepare an isolated copy of the project changes."
    } else if f.code == "cancelled" {
        "The swarm was cancelled or the lead checkout changed."
    } else if f.code == "run_not_found" {
        "This chat no longer has that swarm."
    } else if f.code == "capability_denied" {
        "This chat cannot start the requested workers."
    } else {
        "Could not run the swarm. Check the project, worker settings and task details."
    }
}

fn invalid(msg: impl Into<String>) -> Failure {
    fail("invalid_request", msg)
}
fn run(call: &Call, args: &Args) -> Outcome {
    let lead = access::writing_caller(call.scope)?.agent;
    if call.scope.subagent || lead.is_subagent() {
        return Err(fail(
            "capability_denied",
            "Only a lead chat can run a swarm.",
        ));
    }
    let action = text(args, "action").unwrap_or("");
    if action == "start" {
        return start(call, &lead, args);
    }
    if !matches!(action, "status" | "wait" | "stop") {
        return Err(invalid("Choose start, status, wait or stop."));
    }
    let id = text(args, "swarmId").ok_or_else(|| invalid("Pass swarmId from start."))?;
    let workers: Vec<_> = agents::helpers_of(&lead.id)
        .into_iter()
        .filter(|w| {
            w.team()
                .is_some_and(|(t, r)| t == id && r == agents::SWARM_ROLE)
        })
        .collect();
    if workers.is_empty() {
        return Err(fail("run_not_found", "No such swarm under this chat."));
    }
    if action == "stop" {
        for w in &workers {
            if w.worker_pending() {
                w.stop_with_helpers();
            }
        }
    }
    let timeout = Duration::from_millis(
        chats::wait_ms(args.get("timeoutMs").and_then(Value::as_i64)).min(60000),
    );
    if action == "wait" {
        let turn = lead.turn_started();
        let now = Instant::now();
        loop {
            access::writing_caller(call.scope)?;
            if call.cancelled.load(Ordering::Acquire) || lead.turn_started() != turn {
                return Err(fail("cancelled", "The swarm wait ended with its calling turn."));
            }
            let left = timeout.saturating_sub(now.elapsed());
            if left.is_zero() || !workers.iter().any(|w| w.worker_pending()) {
                break;
            }
            std::thread::sleep(left.min(Duration::from_millis(100)));
        }
    }
    Ok(report(call, id, &workers, action == "wait"))
}

fn report(call: &Call, id: &str, workers: &[Arc<Agent>], wait: bool) -> Value {
    call.links(
        workers
            .iter()
            .map(|w| chat_chip(&w.id, &w.name()))
            .collect(),
    );
    let mut done = true;
    let mut rows = Vec::with_capacity(workers.len());
    for w in workers {
        let (status, reply) = if w.worker_pending() {
            done = false;
            ("working", String::new())
        } else {
            let (status, reply) = w.routine_outcome();
            // The process reader consumes the stop flag and records this terminal error.
            match (status, reply.trim()) {
                ("error", "Stopped.") => ("stopped", reply),
                ("ok", "") => ("no_report", reply),
                _ => (status, reply),
            }
        };
        let tree = w.tree();
        rows.push(json!({
            "chatId":w.id, "title":w.name(), "ai":w.ai(), "model":w.model(),
            "method":tree.as_ref().map(|t|if t.is_jj(){"jj"}else{"git"}),
            "branch":tree.as_ref().map(|t|&t.branch),
            "base":tree.as_ref().map(|t|&t.base),
            "folder":tree.as_ref().map(|t|t.folder()),
            "status":status,"report":cut(&reply,8000),
        }));
    }
    json!({"swarmId":id,"done":done,"timedOut":wait&&!done,"workers":rows})
}

struct Task<'a> {
    title: &'a str,
    message: &'a str,
    ai: String,
    model: Option<String>,
    effort: Option<String>,
    account: Option<String>,
}
fn task<'a>(v: &'a Value, lead: &Agent) -> Result<Task<'a>, Failure> {
    let a = v
        .as_object()
        .ok_or_else(|| invalid("Expected a task object."))?;
    if a.keys()
        .any(|k| !matches!(k.as_str(), "title" | "message" | "modelSelection"))
    {
        return Err(invalid(
            "Use title, message and optional modelSelection for each task.",
        ));
    }
    let title = text(a, "title").ok_or_else(|| invalid("Each task needs a title."))?;
    let message = text(a, "message").ok_or_else(|| invalid("Each task needs a message."))?;
    max_len("title", title, 100)?;
    max_len("message", message, 32000)?;
    let (ai, model, effort, account) = chats::selection_arg(a)?;
    let ai = ai.unwrap_or_else(|| lead.ai());
    let same = ai == lead.ai();
    // A running Gemini turn owns the account gate until it ends. A worker
    // waiting for another account would never finish while its lead waits.
    if same
        && ai == "gemini"
        && account
            .as_deref()
            .is_some_and(|name| !lead.account_matches(name))
    {
        return Err(invalid(
            "Use the same Gemini account as the lead or omit account.",
        ));
    }
    let model = model.or_else(|| same.then(|| lead.model()).flatten());
    let effort = effort.or_else(|| same.then(|| lead.last_ask().effort).flatten());
    Ok(Task {
        title,
        message,
        ai,
        model,
        effort,
        account,
    })
}

fn start(call: &Call, lead: &Agent, args: &Args) -> Outcome {
    if let Some(key) = super::opt_text(args, "clientRequestId")? {
        max_len("clientRequestId", &key, 256)?;
        if key.trim().is_empty() {
            return Err(invalid("Use a unique, nonempty clientRequestId."));
        }
    }
    let tasks = args
        .get("tasks")
        .and_then(Value::as_array)
        .filter(|v| (1..=MAX).contains(&v.len()))
        .ok_or_else(|| invalid(format!("Pass 1 to {MAX} tasks.")))?;
    let tasks: Vec<_> = tasks
        .iter()
        .map(|v| task(v, lead))
        .collect::<Result<_, _>>()?;
    let own = lead.project();
    let project = match super::opt_text(args, "projectId")? {
        Some(id) => super::projects::path_of(&id).ok_or_else(super::projects::not_found)?,
        None => own.clone().ok_or_else(|| {
            invalid("Pass projectId from project_list or open a Git project first.")
        })?,
    };
    let local = own
        .as_ref()
        .is_some_and(|p| crate::projects::same(p, &project));
    let folder = if local {
        lead.work_folder()
            .ok_or_else(|| invalid("No project checkout."))?
    } else {
        project.clone()
    };
    let source = Path::new(&folder);
    let method=if local {lead.tree().map(|t|if t.is_jj(){"jj".to_owned()}else{"git".to_owned()})}else{None}.unwrap_or_else(crate::extensions::method);
    let selected=crate::jj::choose(source,&method).map_err(|e|invalid(format!("Git or jj workspace unavailable. {e}")))?;
    let id = uuid_v4();
    let turn = lead.turn_started();
    let mut copies = Vec::new();
    let mut workers = Vec::new();
    let check = || {
        access::writing_caller(call.scope)?;
        if lead.turn_started() != turn
            || call.cancelled.load(Ordering::Acquire)
            || lead.project() != own
            || (local && lead.work_folder().as_ref() != Some(&folder))
            || (local && lead.tree().is_some_and(|t| !chat_tree::valid_worker(&t)))
        {
            return Err(fail(
                "cancelled",
                "Swarm cancelled or the lead checkout changed.",
            ));
        }
        Ok(())
    };
    let prepared = (|| {
        for task in &tasks {
            check()?;
            copies.push(chat_tree::copy_using(source, task.title,selected).map_err(invalid)?);
        }
        for (task, (tree, head, digest)) in tasks.iter().zip(&copies) {
            if !chat_tree::valid_worker(tree)
                || head != &copies[0].1
                || digest != &copies[0].2
                || tree.base != copies[0].0.base
            {
                return Err(invalid("The checkout changed during preparation."));
            }
            let w = agents::spawn_worktree_worker(
                lead,
                &id,
                task.title,
                &project,
                &task.ai,
                task.model.clone(),
                tree.clone(),
            )
            .ok_or_else(|| fail("capability_denied", "Cannot allocate a worker."))?;
            workers.push(w.clone());
            w.set_pick(task.model.as_deref(), task.effort.as_deref());
            if let Some(acc) = &task.account {
                w.pick_account(acc).map_err(invalid)?;
            }
        }
        check()
    })();
    if let Err(e) = prepared {
        for w in workers {
            agents::purge_helper(&w.id);
        }
        for (tree, head, _) in copies {
            chat_tree::discard_copy(source, &tree, &head);
        }
        return Err(e);
    }
    for ((w, task), (tree, _, _)) in workers.iter().zip(tasks).zip(&copies) {
        let msg = format!(
            "Work only in your assigned checkout {} ({}). It includes the lead's existing edits. Preserve them. Do not switch branches, merge, commit or push. Report files changed, tests and any blockers.\n\n{}",
            tree.folder().display(),
            tree.branch,
            task.message
        );
        let ask = Ask {
            full: true,
            model: task.model,
            effort: task.effort,
            from: Sender::Chat(lead.id.clone()),
            ..Default::default()
        };
        // Claim each turn synchronously so a wait cannot race its startup.
        // Sign-in and model setup then run on the individual worker thread.
        if let Err(why) = check()
            .map_err(|e| e.message)
            .and_then(|_| w.start_ask(&msg, &ask))
        {
            w.put("error", json!({"text":why}));
            w.put("done", json!({}));
        }
    }
    let mut result = report(call, &id, &workers, false);
    result["sourceFolder"] = json!(folder);
    result["sourceCommit"] = json!(&copies[0].1);
    Ok(result)
}
