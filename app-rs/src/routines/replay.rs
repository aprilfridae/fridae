//! Historical inputs stay in the private scheduler file. Public snapshots only
//! describe availability and provenance. Current account permissions still apply.
use super::*;
const MAX_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Input {
    scope: String,
    prompt: String,
}

// The task, notes, one-off details and upstream evidence are historical.
// A different checkout, recipient, profile or executable pipeline invalidates the input.
fn scope(r: &Routine) -> String {
    paths::sha256(
        json!([
            r.id, r.project, r.chat_id, r.agent_id, r.deliver, r.worktree, r.stages, r.no_agent
        ])
        .to_string(),
    )
}

impl Input {
    pub(super) fn capture(r: &Routine, prompt: &str) -> Option<Self> {
        if r.no_agent || r.chat_id.is_none() || prompt.len() > MAX_BYTES {
            return None;
        }
        let mut v = json!(prompt);
        crate::app_mcp::keys::global().redact_value(&mut v);
        let prompt = crate::compact::mask(v.as_str()?);
        (prompt.len() <= MAX_BYTES).then(|| Self {
            scope: scope(r),
            prompt,
        })
    }
}

pub(super) fn available(r: &Routine, run: &RunRecord) -> bool {
    run.status != "running"
        && run.finished_at.is_some()
        && run
            .input
            .as_ref()
            .is_some_and(|input| input.scope == scope(r) && input.prompt.len() <= MAX_BYTES)
}

pub(super) fn lookup(r: &Routine, run_id: &str) -> Result<String> {
    let run = r
        .runs
        .iter()
        .find(|run| run.id == run_id)
        .ok_or("No such run in this routine. Use get to select a saved run.")?;
    if !available(r, run) {
        bail!("No compatible saved input for this run. A fresh run uses current data.")
    }
    // Keep historical inputs, but omit instructions to write live checkpoints
    // from both the Markdown prompt and snapshots saved before the switch.
    let report = "Report the result without updating the live routine.";
    let prompt = run.input.as_ref().unwrap().prompt
        .replacen(&format!("{HOW_IT_REPORTS} Routine id {}", r.id), report, 1)
        .replacen(crate::agents::JOB_NOTES_PROMPT, "Verify the current PROJECT.md without changing job notes.", 1)
        .replacen(&format!("{HOW_IT_REPORTS} What the next run must know, save with the tool cronjob, action note (id {}).", r.id), report, 1);
    Ok(format!(
        "[Replay of {} from {} (Unix seconds), trigger {}]\nUse these historical inputs. Verify the live checkout and prior effects first. Do not repeat completed actions, send external notifications or change routine notes.\n\n{}",
        run.id,
        run.started_at,
        run.trigger,
        prompt
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_mcp::tools::testing::serial;
    #[test]
    fn a_worker_replays_a_saved_event_without_polling_or_advancing_its_live_schedule() {
        let _s = serial();
        let rig = crate::manager::tests::Rig::new("worker-replay");
        crate::manager::set_works(&rig.project, true).unwrap();
        let result = api_post(
            &json!({"action":"create","name":"Release check","prompt":"Current task","project":rig.project,"chat_id":rig.chat,"schedule":"daily at 9am","repeat":3}),
        );
        let id = result["routines"][0].text("id");
        let a = own_chat(id).unwrap();
        update_routine_and_notify(&dir(), id, |r| {
            r.monitor_url = Some("invalid://must-not-fetch".into());
            r.pre_check = Some("exit 1".into());
            r.last_digest = Some("before".into());
            r.consecutive_failures = 2;
            r.notepad.insert("cursor".into(), "live".into());
            r.push_run(RunRecord {
                id: "run-event".into(),
                trigger: "webhook".into(),
                started_at: 101.0,
                finished_at: Some(102.0),
                status: "ok".into(),
                input: Input::capture(r, "Original task. Issue 451."),
                ..Default::default()
            });
            true
        });
        let before = find_by_id_or_name(id, None).unwrap();
        a.set_running_for_test(true);
        let replay = json!({"action":"replay","id":id,"run_id":"run-event"});
        assert_eq!(api_post(&replay)["ok"], true);
        assert_ne!(api_post(&replay)["ok"], true);
        a.set_running_for_test(false);
        let end = Instant::now() + secs(10);
        loop {
            if a.log_snapshot().iter().any(|e| {
                e["kind"] == "user"
                    && e.text("text").contains("Original task. Issue 451.")
                    && !e.text("text").contains("Current task")
            }) {
                break;
            }
            assert!(
                Instant::now() < end,
                "the worker never received its original task"
            );
            sleep(millis(25));
        }
        let after = find_by_id_or_name(id, None).unwrap();
        assert_eq!(after.runs[0].replay_of.as_deref(), Some("run-event"));
        assert_eq!(after.runs[0].trigger, "replay");
        assert_eq!(after.runs.len(), 2);
        assert_eq!(after.last_digest, before.last_digest);
        assert_eq!(after.notepad, before.notepad);
        assert_eq!(after.next_run_at, before.next_run_at);
        assert_eq!(after.repeat_completed, before.repeat_completed);
        assert_eq!(after.consecutive_failures, before.consecutive_failures);
        api_post(&json!({"action":"delete","id":id}));
    }

    #[test]
    fn replay_keeps_the_event_and_original_task_private_across_restart() {
        let _s = serial();
        let root = std::env::temp_dir().join(paths::random_hex(10));
        fs::create_dir_all(&root).unwrap();
        let mut r = Routine {
            id: "routine-a".into(),
            name: "Review".into(),
            prompt: "Review release".into(),
            chat_id: Some("owner".into()),
            ..Default::default()
        };
        let event = extra_section("webhook", "<untrusted_data>event-912</untrusted_data>");
        let original = format!("{}\n{event}", compose_prompt(&r));
        let input = Input::capture(&r, &original);
        r.push_run(RunRecord {
            id: "run-first".into(),
            trigger: "webhook".into(),
            started_at: 1234.0,
            finished_at: Some(1235.0),
            status: "ok".into(),
            input,
            ..Default::default()
        });
        assert!(save_to_dir(&root, &[r]));
        let mut r = load_from_dir(&root, 1500.0).remove(0);
        fs::remove_dir_all(&root).unwrap();
        r.prompt = "Different task".into();
        r.notepad.insert("cursor".into(), "later".into());
        let public = r.to_json();
        assert_eq!(public["runs"][0]["replayable"], true);
        assert!(!public.to_string().contains("event-912"));
        assert!(!json!(r).to_string().contains("event-912"));
        let replay = lookup(&r, "run-first").unwrap();
        for fact in ["webhook", "1234", "Review release", &event] {
            assert!(replay.contains(fact), "{replay}");
        }
        assert!(!replay.contains("action note"));
        assert!(!replay.contains(crate::agents::JOB_NOTES_PROMPT));
        assert!(replay.contains("Report the result without updating the live routine."));
        let legacy = format!("{HOW_IT_REPORTS} What the next run must know, save with the tool cronjob, action note (id {}).", r.id);
        r.runs[0].input.as_mut().unwrap().prompt = legacy;
        assert!(!lookup(&r, "run-first").unwrap().contains("action note"));
        assert!(!replay.contains("Different task") && !replay.contains("later"));
        r.project = Some("another checkout".into());
        assert!(lookup(&r, "run-first").is_err());
        assert!(lookup(&r, "missing").is_err());
        assert!(Input::capture(&r, &"q".repeat(65_537)).is_none());
    }
}
