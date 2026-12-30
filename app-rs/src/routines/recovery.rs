//! A schedule advance and its unstarted CLI occurrence share one atomic file.
//! Never infer that a prompt was undelivered from silence or an error string.
use super::*;

pub(super) fn scope(r: &Routine) -> Option<String> {
    scope_on(r, crate::cli_bot::server())
}

fn scope_on(r: &Routine, server: bool) -> Option<String> {
    if !server || r.no_agent {
        return None;
    }
    let (owner, worker, provider) = cli_owner(r)?;
    Some(paths::sha256(
        json!([
            r.id,
            r.project,
            owner,
            r.agent_id,
            worker,
            provider,
            r.model,
            r.effort,
            r.schedule,
            r.prompt,
            r.pre_check,
            r.stages,
            (r.updated_at * 1000.) as u64
        ])
        .to_string(),
    ))
}

pub(super) fn pending(status: &str) -> bool {
    matches!(
        status,
        "reserved" | "retry_pending" | "retrying" | "starting"
    )
}

pub(super) fn reserve(r: &mut Routine, scope: String, now: f64) -> String {
    let id = format!("run-{}", paths::random_hex(8));
    r.running_chat_id = Some(format!("pending-{id}"));
    r.push_run(RunRecord {
        id: id.clone(),
        started_at: now,
        trigger: "schedule".into(),
        status: "reserved".into(),
        reservation: Some(scope),
        ..Default::default()
    });
    id
}

pub(super) fn owns(r: &Routine, id: &str) -> bool {
    r.running_chat_id
        .as_deref()
        .and_then(|v| v.strip_prefix("pending-"))
        == Some(id)
        && r.runs
            .first()
            .is_some_and(|run| run.id == id && pending(&run.status))
}

pub(super) fn finish(r: &mut Routine, id: &str, status: &str, reason: &str, now: f64) -> bool {
    if !owns(r, id) {
        return false;
    }
    let run = &mut r.runs[0];
    run.status = status.into();
    run.finished_at = Some(now);
    run.error = Some(reason.into());
    run.reservation = None;
    r.running_chat_id = None;
    outcome(r, status, reason, now);
    true
}

pub(super) fn restart(r: &mut Routine, now: f64) -> bool {
    let Some(run) = r.runs.first() else {
        return false;
    };
    let id = run.id.clone();
    if !owns(r, &id) {
        return false;
    }
    match run.status.as_str() {
        "reserved" | "retry_pending" => r.runs[0].status = "retry_pending".into(),
        "retrying" => {
            finish(
                r,
                &id,
                "error",
                "The one recovery attempt was interrupted before dispatch.",
                now,
            );
        }
        _ => {
            finish(
                r,
                &id,
                "stopped",
                "Interrupted after dispatch began. Inspect existing work before running again.",
                now,
            );
        }
    }
    true
}

/// Do not change the configured breaker for other execution paths.
pub(super) fn outcome(r: &mut Routine, status: &str, reason: &str, now: f64) -> bool {
    let configured = r.max_consecutive_failures;
    r.max_consecutive_failures = 3;
    let opened = record_outcome_in(r, status, reason, now);
    r.max_consecutive_failures = configured;
    opened
}

/// Persist the point of no return before even a pre-check can have effects.
pub(super) fn start(root: &Path, list: &mut [Routine], id: &str, run: &str) -> Result {
    let r = list
        .iter_mut()
        .find(|r| r.id == id)
        .ok_or("Routine not found.")?;
    if !owns(r, run) || !matches!(r.runs[0].status.as_str(), "reserved" | "retrying") {
        bail!("{BUSY} starting or running.");
    }
    r.runs[0].status = "starting".into();
    if !save_to_dir(root, list) {
        bail!("Could not persist the start of this routine. No command was sent.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_four_server_providers_and_the_original_scope_can_recover() {
        let mut r = Routine {
            id: "rt-test".into(),
            agent_id: Some("bot".into()),
            ..Default::default()
        };
        for kind in ["claude", "chatgpt", "gemini", "opencode"] {
            r.ai = Some(kind.into());
            assert!(scope_on(&r, false).is_none());
            let scope = scope_on(&r, true).unwrap();
            r.prompt.push('x');
            assert_ne!(scope_on(&r, true).unwrap(), scope);
        }
        for kind in ["grok", "cloud", "cursor"] {
            r.ai = Some(kind.into());
            assert!(scope_on(&r, true).is_none());
        }
        r.ai = Some("claude".into());
        r.agent_id = None;
        assert!(scope_on(&r, true).is_none());
    }

    #[test]
    fn a_recovered_run_must_commit_its_unique_start_before_doing_anything() {
        let root = std::env::temp_dir().join(format!("routine-claim-{}", paths::random_hex(2)));
        fs::create_dir_all(&root).unwrap();
        let mut list = vec![Routine {
            id: "rt-test".into(),
            enabled: true,
            ..Default::default()
        }];
        let id = reserve(&mut list[0], "scope".into(), 11.);
        assert!(save_to_dir(&root, &list));
        let mut recovered = load_from_dir(&root, 12.);
        assert_eq!(recovered[0].runs[0].status, "retry_pending");
        recovered[0].runs[0].status = "retrying".into();
        assert!(save_to_dir(&root, &recovered));
        let bad_root = root.join("file");
        fs::write(&bad_root, "blocked").unwrap();
        assert!(start(&bad_root, &mut recovered.clone(), "rt-test", &id).is_err());
        assert!(start(&root, &mut recovered, "rt-test", "wrong").is_err());
        start(&root, &mut recovered, "rt-test", &id).unwrap();
        assert!(start(&root, &mut recovered, "rt-test", &id).is_err());
        let final_state = load_from_dir(&root, 13.);
        assert_eq!(final_state[0].runs[0].status, "stopped");
        assert_eq!(final_state[0].runs[0].id, id);
        fs::remove_dir_all(root).unwrap();
    }
}

/// Resolve outside the scheduler lock. A connected service can own a chat
/// whose fallback AI is a local CLI. The service takes precedence.
fn cli_owner(r: &Routine) -> Option<(Option<String>, bool, String)> {
    let owner = r.hears();
    let manager = owner.as_deref().and_then(crate::manager::of_chat);
    let worker = manager.as_ref().is_some_and(|m| m.works);
    let service = manager
        .as_ref()
        .filter(|m| m.there && !m.by.is_empty() && m.by != "fridae")
        .map(|m| m.by.clone())
        .or_else(|| owner.as_deref().and_then(crate::bots::home_of));
    if let Some(id) = service {
        return crate::bots::supported_local_cli(&id).then_some((owner, worker, id));
    }
    if manager.is_none() && r.agent_id.is_none() {
        return None;
    }
    let ai = manager
        .as_ref()
        .filter(|m| m.works)
        .and_then(|m| agents::get(&m.chat))
        .map(|a| a.ai())
        .or_else(|| r.ai.clone())
        .unwrap_or_else(paths::default_ai);
    matches!(ai.as_str(), "claude" | "gemini" | "chatgpt" | "opencode")
        .then_some((owner, worker, ai))
}

pub(super) fn lite(r: &Routine) -> bool {
    !crate::cli_bot::server() && cli_owner(r).is_some()
}
