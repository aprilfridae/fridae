//! Claude Code stream-json protocol layer over `live::Live`.

use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Instant, SystemTime},
};
#[cfg(test)]
use std::time::Duration;

use serde_json::{Value, json};

pub use crate::live::{CLOSE_WAIT, IDLE, KEEP, Line, Live};
use crate::{live::backoff_secs, paths};

const REFRESH_TTL_SECS: u64 = 5 * 60;
const BINARY_CHECK_SECS: u64 = 30;

type BinaryFp = (PathBuf, Option<SystemTime>);

#[derive(Default)]
struct ModelCache {
    models: Vec<(String, String)>,
    last_probe: Option<Instant>,
    last_fp_check: Option<Instant>,
    failures: u32,
    binary_fp: Option<BinaryFp>,
}

static MODELS: Mutex<ModelCache> = Mutex::new(ModelCache {
    models: Vec::new(),
    last_probe: None,
    last_fp_check: None,
    failures: 0,
    binary_fp: None,
});
static LOADING: AtomicBool = AtomicBool::new(false);

fn lock_models() -> std::sync::MutexGuard<'static, ModelCache> {
    MODELS.lock().unwrap_or_else(|e| e.into_inner())
}

fn binary_fingerprint() -> Option<BinaryFp> {
    let exe = paths::find_agent()?;
    let real = fs::canonicalize(&exe).unwrap_or(exe);
    let mtime = fs::metadata(&real).ok().and_then(|m| m.modified().ok());
    Some((real, mtime))
}

fn refresh_due(empty: bool, elapsed_secs: Option<u64>, failures: u32, binary_changed: bool) -> bool {
    let Some(elapsed) = elapsed_secs else { return true };
    if empty {
        elapsed >= backoff_secs(failures)
    } else {
        elapsed >= REFRESH_TTL_SECS || (binary_changed && elapsed >= BINARY_CHECK_SECS)
    }
}

fn model_choices(reply: &Value) -> Vec<(String, String)> {
    reply["models"].as_array().into_iter().flatten().filter_map(|m| {
        let value = m["value"].as_str()?;
        let id = m["resolvedModel"].as_str().filter(|id| crate::expert_ai::model_id_ok(id)).unwrap_or(value);
        let label = m["displayName"].as_str()?.trim();
        (value != "default" && crate::expert_ai::model_id_ok(id) && !label.is_empty())
            .then(|| (id.to_string(), label.to_string()))
    }).collect()
}

pub fn models() -> Vec<(String, String)> {
    lock_models().models.clone()
}

fn probe_and_store() {
    let fp = binary_fingerprint();
    let listed = paths::find_agent()
        .and_then(|exe| {
            let mut cmd = Command::new(exe);
            cmd.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json",
                "--verbose", "--no-session-persistence", "--strict-mcp-config", "--mcp-config", r#"{"mcpServers":{}}"#,
                "--settings", r#"{"disableAllHooks":true}"#]);
            paths::child_env(&mut cmd, "claude");
            if let Some(home) = crate::agents::claude_home() { cmd.env("HOME", home); }
            let request = json!({"type":"control_request","request_id":"fridae_models","request":{"subtype":"initialize"}}).to_string();
            crate::limits::ask(cmd, &[request], &|v| v["response"]["request_id"] == "fridae_models",
                std::time::Duration::from_secs(10), "Claude Code").ok()
        })
        .map(|reply| model_choices(&reply["response"]["response"]))
        .unwrap_or_default();
    let mut m = lock_models();
    let now = Instant::now();
    m.last_probe = Some(now);
    m.last_fp_check = Some(now);
    if !listed.is_empty() {
        m.models = listed;
        m.failures = 0;
        m.binary_fp = fp;
    } else {
        m.failures = m.failures.saturating_add(1);
    }
    LOADING.store(false, Ordering::SeqCst);
}

fn mark_probe_started() -> bool {
    if LOADING.swap(true, Ordering::SeqCst) {
        return false;
    }
    let mut m = lock_models();
    let now = Instant::now();
    m.last_probe = Some(now);
    m.last_fp_check = Some(now);
    true
}

/// Immediately probes Claude Code's model catalog on the caller's thread (used after sign-in checks).
pub fn refresh_models_now() {
    if !mark_probe_started() {
        return;
    }
    probe_and_store();
}

/// Refreshes Claude Code's model catalog in the background: retries with backoff when empty,
/// every 5 minutes once loaded, or within ~30s after the `claude` binary is upgraded on disk.
pub fn refresh_models() {
    if crate::signin::known_out("claude") {
        return;
    }
    let (empty, elapsed, failures, check_fp, prev_fp) = {
        let mut m = lock_models();
        let empty = m.models.is_empty();
        let elapsed = m.last_probe.map(|t| t.elapsed().as_secs());
        let check_fp = !empty
            && elapsed.is_some_and(|e| e >= BINARY_CHECK_SECS && e < REFRESH_TTL_SECS)
            && m.last_fp_check.is_none_or(|t| t.elapsed().as_secs() >= BINARY_CHECK_SECS);
        if check_fp {
            m.last_fp_check = Some(Instant::now());
        }
        (empty, elapsed, m.failures, check_fp, if check_fp { m.binary_fp.clone() } else { None })
    };
    let binary_changed = check_fp && binary_fingerprint() != prev_fp;
    if refresh_due(empty, elapsed, failures, binary_changed) && mark_probe_started() {
        std::thread::spawn(probe_and_store);
    }
}

pub fn knows(model: &str) -> bool {
    offers(&lock_models().models, model)
}

/// Whether Claude offers `model`, by its `list`. The list is empty until it is loaded, a moment after Fridae opens:
/// until then a full id (`claude-opus-5-6`) is taken as it is, since plain "opus" can be another version.
fn offers(list: &[(String, String)], model: &str) -> bool {
    let full_id = || model.strip_prefix("claude-").is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.[]".contains(&b)));
    crate::agents::MODELS.contains(&model) || list.iter().any(|(id, _)| id == model) || (list.is_empty() && full_id())
}

#[cfg(test)]
pub(crate) fn set_models_for_test(models: Vec<(String, String)>) {
    lock_models().models = models;
}

#[test]
fn catalog_keeps_numbered_choices() {
    let reply = json!({"models":[{"value":"opus","resolvedModel":"claude-opus-5-6","displayName":"Opus 5.6"},{"value":"sonnet","resolvedModel":"claude-sonnet-5-6","displayName":"Sonnet 5.6"},{"value":"claude-sonnet-5","displayName":"Sonnet 5"},{"value":"default","displayName":"Default (recommended)"}]});
    assert_eq!(model_choices(&reply), vec![("claude-opus-5-6".into(),"Opus 5.6".into()),("claude-sonnet-5-6".into(),"Sonnet 5.6".into()),("claude-sonnet-5".into(),"Sonnet 5".into())]);
}

#[test]
fn a_full_model_id_is_kept_until_the_list_is_loaded() {
    let list = vec![("claude-opus-5-6".to_string(), "Opus 5.6".to_string())];
    assert!(offers(&[], "claude-opus-5-6"), "a message sent right after Fridae opens keeps its model");
    assert!(offers(&[], "opus") && offers(&list, "opus") && offers(&list, "claude-opus-5-6"));
    assert!(!offers(&list, "claude-opus-4"), "the loaded list decides");
    assert!(!offers(&[], "gpt-5") && !offers(&[], "claude-") && !offers(&[], "claude-x --flag"));
}

#[test]
fn refresh_due_reloads_after_binary_change_or_ttl() {
    assert!(refresh_due(true, None, 0, false));
    assert!(!refresh_due(true, Some(1), 0, false), "respects empty backoff");
    assert!(!refresh_due(false, Some(60), 0, false), "fresh cache stays put");
    assert!(!refresh_due(false, Some(BINARY_CHECK_SECS - 1), 0, true), "respects binary check cooldown");
    assert!(refresh_due(false, Some(BINARY_CHECK_SECS), 0, true), "reloads after claude binary upgrade");
    assert!(refresh_due(false, Some(REFRESH_TTL_SECS), 0, false), "reloads after TTL even without binary change");
}

/// True when a line begins or belongs to a Claude turn (`init` or `assistant`).
fn turn_line(line: &[u8]) -> bool {
    serde_json::from_slice::<Value>(line).is_ok_and(|e| e["type"] == "assistant" || (e["type"] == "system" && e["subtype"] == "init"))
}

impl Live {
    /// Starts a kept-open Claude Code process with `cmd` and launch `key`.
    pub fn start(cmd: Command, key: String) -> std::io::Result<Arc<Live>> {
        Live::start_as(cmd, key, "claude", turn_line)
    }

    fn send_user(&self, uuid: &str, text: &str, priority: Option<&str>) -> std::io::Result<()> {
        let mut msg = json!({"type": "user", "uuid": uuid, "session_id": "", "parent_tool_use_id": null,
                             "message": {"role": "user", "content": [{"type": "text", "text": text}]}});
        if let Some(p) = priority {
            msg["priority"] = json!(p);
        }
        self.write(&msg)
    }

    fn control(&self, request: Value) -> bool {
        let id = format!("fridae_{}", self.next_request());
        self.write(&json!({"type": "control_request", "request_id": id, "request": request})).is_ok()
    }

    /// Sends one user message with correlation `uuid`.
    pub fn say(&self, uuid: &str, text: &str) -> std::io::Result<()> {
        self.send_user(uuid, text, None)
    }

    /// Steers a running Claude turn over stdin (`priority: "next"` preserves in-flight tools).
    pub fn steer(&self, uuid: &str, text: &str) -> std::io::Result<()> {
        self.send_user(uuid, text, Some("next"))
    }

    /// Switches model live on a warm Claude CLI without respawning.
    pub fn set_model(&self, model: &str) -> bool {
        self.control(json!({"subtype": "set_model", "model": model}))
    }

    /// Applies flag settings (e.g. `effortLevel`) live on a warm Claude CLI.
    pub fn apply_flag_settings(&self, settings: Value) -> bool {
        self.control(json!({"subtype": "apply_flag_settings", "settings": settings}))
    }

    /// Requests interruption of the active turn.
    pub fn interrupt(&self) -> bool {
        self.control(json!({"subtype": "interrupt"}))
    }
}

/// Generates a UUIDv4-shaped message id.
pub fn message_id() -> String {
    let h = paths::random_hex(2);
    format!("{}-{}-4{}-8{}-{}", &h[0..8], &h[8..12], &h[13..16], &h[17..20], &h[20..32])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in for Claude Code: answers every `user` line with a `result` line, an interrupt with nothing.
    fn echo() -> Arc<Live> {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", r#"while read -r line; do case "$line" in *control_request*) ;; *) echo '{"type":"result","is_error":false}';; esac; done; echo bye >&2"#]);
        paths::own_group(&mut cmd);
        Live::start(cmd, "k".into()).unwrap()
    }

    #[test]
    fn a_message_id_looks_like_a_uuid_and_differs_each_time() {
        let (a, b) = (message_id(), message_id());
        assert_eq!(a.len(), 36);
        assert_eq!(a.matches('-').count(), 4);
        assert_ne!(a, b);
    }

    #[cfg(unix)]
    #[test]
    fn two_messages_go_to_one_process_and_closing_it_leaves_nothing() {
        let live = echo();
        for id in ["a", "b"] {
            live.say(id, "hi").unwrap();
            let line = live.lines().recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
            assert!(String::from_utf8_lossy(&line).contains("result"));
        }
        assert!(live.interrupt());
        assert!(live.drain(), "still there between turns");
        assert!(!live.exited());
        live.close();
        assert!(paths::leader_exited(live.pid, Duration::ZERO));
        assert_eq!(live.err_text(Duration::from_secs(2)), "bye", "it ended by itself when its stdin closed");
        assert!(!live.drain(), "its output has ended");
        assert!(live.say("c", "late").is_err());
        live.close(); // a second close is nothing
    }

    #[cfg(unix)]
    #[test]
    fn a_turn_it_starts_by_itself_ends_it_and_one_the_app_asked_for_does_not() {
        // speaks half a second after each message line, whoever is listening
        let talker = || {
            let mut cmd = Command::new("/bin/sh");
            cmd.args(["-c", r#"while read -r line; do sleep 0.5; echo '{"type":"system","subtype":"init"}'; echo '{"type":"assistant"}'; echo '{"type":"result"}'; done"#]);
            paths::own_group(&mut cmd);
            Live::start(cmd, "k".into()).unwrap()
        };
        let asked = talker();
        asked.set_in_turn(true);
        asked.say("a", "hi").unwrap();
        for _ in 0..3 {
            asked.lines().recv_timeout(Duration::from_secs(5)).unwrap();
        }
        asked.set_in_turn(false);
        assert!(!asked.strayed() && !asked.exited(), "the app's own turn is left alone");
        // the same lines with no turn of the app's on it
        asked.say("b", "hi").unwrap();
        assert!(paths::leader_exited(asked.pid, Duration::from_secs(8)), "ended at the first line of the turn");
        assert!(asked.strayed());
        assert!(asked.shut(Duration::from_secs(5)), "its output has ended");
        asked.close();
    }

    #[cfg(unix)]
    #[test]
    fn a_process_that_ignores_its_closed_stdin_is_ended_with_its_tree() {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", "sleep 300 & echo $! ; exec sleep 300"]);
        paths::own_group(&mut cmd);
        let live = Live::start(cmd, "k".into()).unwrap();
        let child: String = String::from_utf8_lossy(&live.lines().recv_timeout(Duration::from_secs(5)).unwrap().unwrap()).trim().to_string();
        live.kill();
        // (a killed orphan is reaped by init a moment later on Linux: until then it is a zombie that still answers)
        let gone = |pid: &str| {
            let p: libc::pid_t = pid.parse().unwrap_or(0);
            (0..40).any(|_| {
                let alive = p > 0 && unsafe { libc::kill(p, 0) == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM) };
                !alive || { std::thread::sleep(Duration::from_millis(50)); false }
            })
        };
        assert!(gone(&live.pid.to_string()));
        assert!(gone(&child), "what it started went with it");
    }
}
