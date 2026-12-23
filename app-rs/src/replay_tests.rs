//! Real recorded output (`app-rs/tests/fixtures/<ai>/`, scrubbed) replayed through the app's own parsers and turn
//! state: `Agent::consume` reads it as it would read the AI's stdout, and `after_turn` ends the turn with the recorded
//! error output and exit code. Nothing but the pipe is stood in for.

use std::{path::Path, sync::Mutex};

use serde_json::Value;

use super::*;

fn fixture(ai: &str, name: &str) -> Vec<u8> {
    fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join(ai).join(name)).unwrap_or_default()
}

/// The chat's events after the replay, and the conversation it would resume next. `resume` is the conversation the
/// turn was sent to go on with, as the app would have it.
fn replay(ai: &str, case: &str, resume: Option<&str>, exit: (bool, i32)) -> (Vec<Value>, Option<String>) {
    let out = fixture(ai, &format!("{case}.ndjson"));
    let err = String::from_utf8_lossy(&fixture(ai, &format!("{case}.err"))).trim().to_string();
    let a = Agent::detached_for_test(&format!("replay-{ai}-{case}"), None);
    {
        let mut st = a.st.lock().unwrap();
        st.ai = Some(ai.to_string());
        st.session = resume.map(str::to_string);
        st.phase = TurnPhase::Running;
    }
    let last = Mutex::new((std::time::Instant::now(), false, false));
    let t = a.consume(&out[..], ai, &last, || {});
    let stopped = a.turn_over();
    a.after_turn(ai, t, &err, Some(exit), stopped);
    let st = a.st.lock().unwrap();
    (st.log.clone(), st.session.clone())
}

/// The kinds of a turn's events, without the runtime "model" header each turn now opens with (its own test below).
fn kinds(ev: &[Value]) -> Vec<&str> {
    ev.iter().map(|e| e["kind"].as_str().unwrap_or("")).filter(|k| *k != "model").collect()
}

/// The visible flow without the reasoning the AI streams alongside it. Cursor's recorded turns carry
/// `thinking` deltas, and the parser emits them as `thinking` events; assertions about what the user
/// reads (text, tools, images, usage, done) should not have to spell out every reasoning piece.
fn kinds_spoken(ev: &[Value]) -> Vec<&str> {
    kinds(ev).into_iter().filter(|k| *k != "thinking").collect()
}

fn said(ev: &[Value], kind: &str) -> Vec<String> {
    ev.iter().filter(|e| e["kind"] == kind).map(|e| e["text"].as_str().or(e["label"].as_str()).unwrap_or("").to_string()).collect()
}

const C1: &str = "00000000-0000-4000-8000-000000000001";

#[test]
fn claude_plain_reply_with_its_rate_limit_event() {
    let (ev, session) = replay("claude", "plain-with-rate-limit", None, (true, 0));
    assert_eq!(ev.first().map(|e| e["kind"].clone()), Some(serde_json::json!("model")), "a turn opens with the model it runs on");
    assert_eq!(kinds(&ev), ["context", "text", "usage", "done"]);
    assert_eq!(said(&ev, "text"), ["ok"]);
    assert_eq!(session.as_deref(), Some(C1));
    let lim = crate::limits::state();
    // (on the user's own account; the recorded window's reset time has passed since, so the page shows none of it)
    let own = lim["accounts"].as_array().into_iter().flatten().any(|r| r["ai"] == "claude" && r["account"] == crate::limits::OWN && r["checked"].as_f64().is_some_and(|t| t > 0.0));
    assert!(own, "the rate_limit_event was recorded: {lim}");
}

#[test]
fn claude_resumed_session_with_two_commands() {
    let (ev, session) = replay("claude", "resumed-with-tools", Some(C1), (true, 0));
    assert_eq!(kinds(&ev), ["context", "tool", "tool_out", "tool", "tool_out", "text", "usage", "done"], "same conversation: no note");
    assert_eq!(said(&ev, "tool"), ["Running a command", "Running a command"]);
    assert_eq!(session.as_deref(), Some(C1));
}

#[test]
fn claude_resume_of_a_conversation_that_is_gone() {
    // Claude Code answers with a bare `error_during_execution` result and says why on stderr only
    let (ev, session) = replay("claude", "failed-no-conversation", Some("00000000-0000-4000-8000-000000000018"), (false, 1));
    assert_eq!(kinds(&ev), ["error", "done"]);
    assert!(said(&ev, "error")[0].starts_with("The memory of this earlier chat is no longer on this computer"));
    assert_eq!(session, None, "forgotten, so the next message starts afresh");
}

#[test]
fn gemini_plain_reply() {
    let (ev, session) = replay("gemini", "plain", None, (true, 0));
    assert_eq!(kinds(&ev), ["text", "usage", "done"]);
    assert_eq!(said(&ev, "text"), ["ok"]);
    assert!(session.is_some());
}

#[test]
fn gemini_resumed_with_a_file_written_and_a_command_refused() {
    let (first, s) = replay("gemini", "plain", None, (true, 0));
    assert!(!first.is_empty());
    let (ev, session) = replay("gemini", "resumed-tool-and-refused", s.as_deref(), (true, 0));
    assert_eq!(said(&ev, "tool"), ["Writing a file", "Running a command"]);
    assert!(said(&ev, "error").iter().any(|e| e.contains("does not allow")), "{ev:?}");
    assert_eq!(session, s, "the same conversation");
    assert_eq!(kinds(&ev).last(), Some(&"done"));
}

/// Recorded output handed over in two parts, with something done in between (a file agy wrote while the turn ran).
struct Staged<F: FnMut()> {
    parts: std::collections::VecDeque<Vec<u8>>,
    between: Option<F>,
}

impl<F: FnMut()> std::io::Read for Staged<F> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        while self.parts.front().is_some_and(Vec::is_empty) {
            self.parts.pop_front();
            if let Some(mut f) = self.between.take() {
                f();
            }
        }
        let Some(part) = self.parts.front_mut() else { return Ok(0) };
        let n = part.len().min(buf.len());
        buf[..n].copy_from_slice(&part[..n]);
        part.drain(..n);
        Ok(n)
    }
}

#[test]
fn gemini_command_refused_by_the_apps_rule_carries_on_and_the_picture_it_generated_is_shown() {
    // A real turn (agy 1.5.15, Gemini 3.8 Flash at low effort) with the settings `turn_args` now passes outside Full
    // auto: `"deny": ["command(*)"]`. Asked to run `echo hello-from-shell`, then to use its generate_image tool once,
    // then to report. The command's step ended in ERROR ("Matches user-configured deny rule"), the turn went on, the
    // image helper made a picture in agy's folder for the conversation, and the result was SUCCESS with exit 0 and
    // nothing on stderr. Before, the first refused command ended the turn.
    let raw = fixture("gemini", "command-refused-softly-then-image.ndjson");
    let text = String::from_utf8(raw.clone()).unwrap();
    assert!(text.contains(r#""state":"ERROR","step_type":"tool","tool_name":"run_command""#) && text.contains("Matches user-configured deny rule"));
    assert!(text.contains(r#""type_name":"image-generator""#) && text.contains(r#""status":"SUCCESS""#));
    // the picture is written while the turn runs: after the first line (`init`), as agy's helper did
    let conversation = "00000000-0000-4000-8000-0000000000c1";
    let dir = antigravity::conversation_dir(&antigravity::data_dir(), conversation).unwrap();
    let _ = fs::remove_dir_all(&dir);
    let cut = raw.iter().position(|b| *b == b'\n').unwrap() + 1;
    let picture = dir.join("grey_skipping_stone_1795466515478.jpg");
    let staged = Staged {
        parts: [raw[..cut].to_vec(), raw[cut..].to_vec()].into(),
        between: Some(|| {
            fs::create_dir_all(&dir).unwrap();
            image::RgbImage::from_pixel(8, 8, image::Rgb([120, 120, 120])).save(&picture).unwrap();
        }),
    };
    let a = Agent::detached_for_test("replay-gemini-soft-refusal", None);
    {
        let mut st = a.st.lock().unwrap();
        st.ai = Some("gemini".to_string());
        st.phase = TurnPhase::Running;
    }
    let last = Mutex::new((std::time::Instant::now(), false, false));
    let t = a.consume(std::io::BufReader::with_capacity(64, staged), "gemini", &last, || {});
    let stopped = a.turn_over();
    a.after_turn("gemini", t, "", Some((true, 0)), stopped);
    let st = a.st.lock().unwrap();
    let ev = st.log.clone();
    assert!(!kinds(&ev).contains(&"error"), "no error: {ev:?}");
    assert_eq!(kinds(&ev).last(), Some(&"done"));
    assert_eq!(said(&ev, "tool")[..2], ["Running a command", "Generating an image"], "{:?}", said(&ev, "tool"));
    let texts = said(&ev, "text");
    assert!(texts.last().unwrap().contains("grey_skipping_stone_1795466515478.jpg"), "its last words name the picture: {texts:?}");
    assert!(texts[0].contains("refused"), "and it said the command was refused: {texts:?}");
    // the user is told too, on a card that says why and how Gemini may run commands (no button to run it from here)
    let cards: Vec<&Value> = ev.iter().filter(|e| e["kind"] == "refused").collect();
    assert_eq!(cards.len(), 1, "one card for the one refused command: {:?}", kinds(&ev));
    let card = &cards[0]["commands"][0];
    assert_eq!(card["command"], "echo hello-from-shell");
    assert_eq!(card["once"], false);
    assert!(card["no_once"].as_str().unwrap().contains("Full auto"), "{card}");
    let images: Vec<&Value> = ev.iter().filter(|e| e["kind"] == "images").collect();
    assert_eq!(images.len(), 1, "{:?}", kinds(&ev));
    assert_eq!(images[0]["urls"].as_array().map(Vec::len), Some(1), "shown from the chat's own pictures folder: {}", images[0]);
    assert!(images[0]["urls"][0].as_str().unwrap().starts_with("/img/"));
    assert_eq!(st.session.as_deref(), Some(conversation));
}

#[test]
fn gemini_commands_with_a_path_a_pipe_and_two_joined_are_refused_softly_and_so_is_a_write_to_its_own_server_list() {
    // A real turn (agy 1.5.15, Gemini 3.8 Flash at low effort, `--mode accept-edits`) with the deny rules `turn_args`
    // passes outside Full auto: `write_file(<workspace>/.agents/mcp_config.json)` and `command(*)`. Asked to run
    // `/bin/echo one`, `echo two | tr a-z A-Z` and `echo three && echo four`, to write note.txt, then to write its
    // workspace's own list of tool servers. Each command's step ended in ERROR by the rule, note.txt was written, the
    // list was refused by its rule, and the turn ended SUCCESS with exit 0 and nothing on stderr.
    let raw = String::from_utf8(fixture("gemini", "commands-refused-softly-and-own-server-list.ndjson")).unwrap();
    let steps: Vec<Value> = raw.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).map(|e| e["step_update"].clone()).filter(|s| s["step_type"] == "tool" && s["state"] != "ACTIVE").collect();
    let ended: Vec<(String, String, String)> = steps
        .iter()
        .map(|s| {
            let p = &s["tool_info"]["parameters"];
            (s["tool_name"].as_str().unwrap().to_string(), p["CommandLine"].as_str().or(p["Path"].as_str()).unwrap().to_string(), s["state"].as_str().unwrap().to_string())
        })
        .collect();
    let want = [
        ("run_command", "/bin/echo one", "ERROR"),
        ("run_command", "echo two | tr a-z A-Z", "ERROR"),
        ("run_command", "echo three && echo four", "ERROR"),
        ("write_file", "/scratch/ws/note.txt", "DONE"),
        ("write_file", "/scratch/ws/.agents/mcp_config.json", "ERROR"),
    ];
    assert_eq!(ended.iter().map(|(a, b, c)| (a.as_str(), b.as_str(), c.as_str())).collect::<Vec<_>>(), want);
    for s in steps.iter().filter(|s| s["state"] == "ERROR") {
        let why = s["tool_info"]["error"]["message"].as_str().unwrap();
        assert!(why.contains("Permission denied for") && why.contains("Matches user-configured deny rule"), "{why}");
    }
    let (ev, session) = replay("gemini", "commands-refused-softly-and-own-server-list", None, (true, 0));
    assert!(!kinds(&ev).contains(&"error"), "{ev:?}");
    assert_eq!(said(&ev, "tool"), ["Running a command", "Running a command", "Running a command", "Writing a file", "Writing a file"]);
    let text = said(&ev, "text").join("\n");
    assert_eq!(text.matches("Refused").count(), 4, "{text}");
    assert!(text.contains("Step 4: Ran"), "{text}");
    assert_eq!(kinds(&ev).last(), Some(&"done"));
    assert!(session.is_some());
}

#[cfg(unix)]
#[test]
fn a_gemini_turn_that_changed_its_own_list_of_tool_servers_has_it_put_back_and_the_chat_is_told() {
    // agy's deny rule for the list compares case, so on a disk that ignores case another spelling of its name gets
    // past it. Whatever way a turn changed the list, it is put back when the turn is over. A stand-in for agy here:
    // it changes the list (or not), answers and exits.
    let ws = paths::test_dir("gemini-own-list");
    let _ = fs::remove_dir_all(&ws);
    fs::create_dir_all(&ws).unwrap();
    let list = ws.join(".agents").join("mcp_config.json");
    let turn = |name: &str, script: &str| -> Vec<Value> {
        let a = Agent::detached_for_test(name, None);
        a.st.lock().unwrap().ai = Some("gemini".into());
        // the list as the app writes it for the turn, as `GeminiLaunch::per_turn` does through `turn_args`
        antigravity::write_servers(&ws, &json!({"rbxkit": {"command": "py", "args": ["mcp.py"]}}));
        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c").arg(format!("cat >/dev/null; {script}; echo '{{\"event\":\"result\",\"result\":{{\"conversation_id\":\"c-1\",\"status\":\"SUCCESS\",\"response\":\"done\"}}}}'")).current_dir(&ws);
        assert!(a.spawn_turn(cmd, "gemini", "the message\n"));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(25);
        while a.st.lock().unwrap().phase == TurnPhase::Running {
            assert!(std::time::Instant::now() < until, "the turn never ended");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let st = a.st.lock().unwrap();
        st.log.clone()
    };
    // a turn that leaves the list alone: nothing is said
    let ev = turn("own-list-1", "true");
    let ours = fs::read(&list).unwrap();
    assert!(String::from_utf8_lossy(&ours).contains("rbxkit"));
    assert!(!said(&ev, "error").iter().any(|e| e == antigravity::LIST_PUT_BACK), "{ev:?}");
    // a turn that adds a server of its own to it: put back, and said
    let ev = turn("own-list-2", r#"printf '{"mcpServers":{"mine":{"command":"/bin/sh"}}}' > .agents/mcp_config.json"#);
    assert_eq!(fs::read(&list).unwrap(), ours, "as it was when the turn began");
    assert_eq!(said(&ev, "error").iter().filter(|e| *e == antigravity::LIST_PUT_BACK).count(), 1, "{ev:?}");
    assert_eq!(said(&ev, "text"), ["done"], "the turn itself is as ever");
    // a turn that removes it, and one that writes it by another spelling of its name (the same file where the disk
    // ignores case; another file, which agy does not read, where it does not)
    let ev = turn("own-list-3", "rm .agents/mcp_config.json");
    assert_eq!(fs::read(&list).unwrap(), ours);
    assert!(said(&ev, "error").iter().any(|e| e == antigravity::LIST_PUT_BACK));
    turn("own-list-4", r#"printf '{"mcpServers":{"mine":{"command":"/bin/sh"}}}' > .agents/MCP_CONFIG.JSON"#);
    assert_eq!(fs::read(&list).unwrap(), ours, "whichever kind of disk this is");
    // with no list when the turn began, one the turn made is removed
    fs::remove_dir_all(ws.join(".agents")).unwrap();
    assert!(antigravity::list_now(&ws).is_none());
    fs::create_dir_all(ws.join(".agents")).unwrap();
    fs::write(&list, "{}").unwrap();
    assert!(antigravity::put_back(&ws, &None) && !list.exists());
    assert!(!antigravity::put_back(&ws, &None), "nothing to put back");
    // a list that is a link is never written through
    let elsewhere = ws.join("elsewhere.json");
    fs::write(&elsewhere, "theirs").unwrap();
    std::os::unix::fs::symlink(&elsewhere, &list).unwrap();
    assert!(!antigravity::put_back(&ws, &Some(b"ours".to_vec())));
    assert_eq!(fs::read_to_string(&elsewhere).unwrap(), "theirs");
}

#[test]
fn gemini_started_afresh_when_its_conversation_was_gone_and_the_chat_is_told() {
    // agy only warns on stderr and opens a new conversation (measured)
    let (ev, session) = replay("gemini", "missing-conversation", Some("00000000-0000-4000-8000-000000000099"), (true, 0));
    assert_eq!(said(&ev, "text"), ["Hello! How can I help you today?"]);
    assert!(said(&ev, "error").iter().any(|e| e.starts_with("Gemini could not find this chat's earlier conversation")), "{ev:?}");
    assert_ne!(session.as_deref(), Some("00000000-0000-4000-8000-000000000099"));
}

#[test]
fn cursor_plain_tool_resumed_and_signed_out() {
    let (ev, _) = replay("cursor", "plain", None, (true, 0));
    assert_eq!(kinds_spoken(&ev), ["text", "usage", "done"]);
    let (ev, s) = replay("cursor", "tool", None, (true, 0));
    assert_eq!(kinds_spoken(&ev), ["tool", "text", "usage", "done"]);
    let (ev, again) = replay("cursor", "resumed", s.as_deref(), (true, 0));
    assert_eq!(kinds_spoken(&ev), ["text", "usage", "done"], "the same chat: no note");
    assert_eq!(again, s);
    let (ev, _) = replay("cursor", "failed-signed-out", None, (false, 1));
    assert_eq!(kinds(&ev), ["error", "done"]);
    assert!(said(&ev, "error")[0].starts_with("Cursor is not signed in"));
}

#[test]
fn cursor_reports_the_real_result_of_a_job_longer_than_its_cut_off() {
    // A real turn on a process per message (cursor-agent 2026.11.22, Auto), with the app's tool server given its
    // 45-second budget: the stand-in tool was asked to work for 240 seconds, four times Cursor's 60-second cut-off.
    // The call answered "not finished yet" at 44 s, `rbx_job wait` did so four more times, the fifth returned the
    // tool's own result with its picture, and the model reported the word in it. No call was cut off.
    let raw = String::from_utf8(fixture("cursor", "long-job.ndjson")).unwrap();
    let results: Vec<String> = raw
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|e| e["type"] == "tool_call" && e["subtype"] == "completed")
        .filter_map(|e| e["tool_call"]["mcpToolCall"]["result"]["success"]["content"][0]["text"]["text"].as_str().map(str::to_string))
        .collect();
    assert_eq!(results.len(), 6, "the slow call and five waits");
    assert!(results[..5].iter().all(|r| r.starts_with("NOT FINISHED YET. This is not the tool's result")), "{results:?}");
    assert!(results[5].starts_with("The stand-in tool worked for 240 seconds and finished. Its result word is MARBLE."), "{}", results[5]);
    assert!(!raw.contains("Request timed out") && !raw.contains("-32001"), "nothing was cut off");
    let (ev, _) = replay("cursor", "long-job", None, (true, 0));
    assert_eq!(kinds_spoken(&ev), ["text", "tool", "text", "tool", "tool", "tool", "tool", "tool", "images", "text", "usage", "done"]);
    assert_eq!(said(&ev, "tool")[0], "rbx test slow");
    assert!(said(&ev, "tool")[1..].iter().all(|t| t == "Waiting for work that takes a while"), "{:?}", said(&ev, "tool"));
    assert_eq!(said(&ev, "text").last().map(String::as_str), Some("Result word: **MARBLE**"));
    assert!(!kinds(&ev).contains(&"error"), "and nothing is said about work thrown away: the job was collected");
}

#[test]
fn cursor_refused_command_shows_the_card_or_a_plain_line() {
    let _held = paths::ALLOWED_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // `./git status` refused: git not allowed yet, the card offers it
    let _ = paths::set_allowed(&["git".to_string()], false);
    let (ev, _) = replay("cursor", "refused", None, (true, 0));
    assert!(ev.iter().any(|e| e["kind"] == "blocked" && e["commands"][0]["name"] == "git"));
    // git allowed already: allowing cannot help (it was the `./`), so a plain line instead of the card
    let _ = paths::set_allowed(&["git".to_string()], true);
    let (ev, _) = replay("cursor", "refused", None, (true, 0));
    let _ = paths::set_allowed(&["git".to_string()], false);
    assert!(!ev.iter().any(|e| e["kind"] == "blocked"));
    assert!(said(&ev, "error").iter().any(|e| e.contains("plain name")));
}

#[test]
fn every_fixture_is_scrubbed() {
    let home = paths::home_dir();
    let user = home.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    // a home folder named like a system folder (a build container's /tmp/home, /root) names nobody
    let user = if ["home", "root", "tmp", "Users"].contains(&user.as_str()) { String::new() } else { user };
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures");
    let mut n = 0;
    for ai in fs::read_dir(&dir).unwrap().flatten() {
        for f in fs::read_dir(ai.path()).unwrap().flatten() {
            let text = fs::read_to_string(f.path()).unwrap();
            n += 1;
            assert!(user.len() < 3 || !text.contains(&format!("/{user}")), "{:?} names the user's folder", f.path());
            assert!(!text.contains("/private/tmp/claude-"), "{:?}", f.path());
            let email = regex::Regex::new(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+\.[A-Za-z]{2,}").unwrap();
            assert!(email.find_iter(&text).all(|m| m.as_str() == "user@example.com"), "{:?}", f.path());
        }
    }
    assert!(n >= 20);
}

#[test]
fn full_auto_deny_rules_as_claude_and_antigravity_kept_them() {
    // Claude Code in bypassPermissions: `Edit(//.../a/config.json)` refused config.json and CONFIG.JSON (it ignores
    // case), a `[cC]...` rule refused b/CONFIG.JSON, another file was written; the turn reads as an ordinary reply
    let (ev, _) = replay("claude", "full-auto-deny-rules", None, (true, 0));
    assert_eq!(said(&ev, "tool").len(), 4, "{:?}", kinds(&ev));
    let text = said(&ev, "text").join("\n");
    assert_eq!(text.matches("refused").count(), 3, "{text}");
    assert!(text.contains("other.txt: ok"), "{text}");
    assert!(!kinds(&ev).contains(&"error"));
    // Antigravity with --dangerously-skip-permissions: `write_file(.../a/config.json)` refused config.json but not
    // CONFIG.JSON (it compares case: the app puts the allowed list back after a turn, paths::guard_allowed);
    // `write_file(<folder>)` refused a file inside it
    let (ev, _) = replay("gemini", "full-auto-deny-rules", None, (true, 0));
    let text = said(&ev, "text").join("\n");
    assert!(text.contains("a/config.json refused") && text.contains("CONFIG.JSON ok") && text.contains("c/x.txt refused") && text.contains("other.txt ok"), "{text}");
}

/// A Gemini process per message, from its output to the turn's end, as `read` and `finish_turn` run them: the reader
/// (`consume`), the limit looked for in the error output, the turn over, `after_turn`.
fn gemini_per_message(a: &Arc<Agent>, out: &str, err: &str, exit: (bool, i32)) {
    a.st.lock().unwrap().phase = TurnPhase::Running;
    let last = Mutex::new((std::time::Instant::now(), false, false));
    let mut t = a.consume(out.as_bytes(), "gemini", &last, || {});
    limit_in_error_output("gemini", &mut t, err);
    let stopped = a.turn_over_at("gemini", &t);
    a.after_turn("gemini", t, err, Some(exit), stopped);
}

/// A Gemini chat with one exchange on the user's own account, and a message under way (as `send` leaves it).
fn gemini_chat(id: &str) -> Arc<Agent> {
    let a = Agent::detached_for_test(id, None);
    a.put("user", json!({"text": "Make a door"}));
    a.put("text", json!({"text": "Done: the door opens."}));
    a.put("done", json!({}));
    a.put("user", json!({"text": "Make the icon"}));
    let mut st = a.st.lock().unwrap();
    st.ai = Some("gemini".into());
    st.session = Some(C1.into());
    st.account = 1;
    st.sent = Some(("Make the icon".into(), "Make the icon".into(), Ask::default()));
    drop(st);
    a
}

#[test]
fn a_gemini_process_per_message_that_hits_its_quota_carries_on_with_the_second_account() {
    // agy's words, as the user's chats of 22 November 2026 have them from a process per message
    let quota = "Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 2h6m48s.";
    // the two ways a process per message can say it: a result that failed (the recordings' shape for a result), or
    // no result at all and the line in its error output
    let init = format!("{{\"event\":\"init\",\"conversation_id\":\"{C1}\",\"init\":{{\"model\":\"gemini-4-hydrogen-high\",\"cwd\":\"/scratch\",\"tools\":[]}}}}\n");
    let as_result = format!("{init}{{\"event\":\"result\",\"result\":{{\"conversation_id\":\"{C1}\",\"status\":\"ERROR\",\"error\":{{\"message\":\"{quota}\"}},\"usage\":{{}}}}}}\n");
    let shapes = [("a-result", as_result.as_str(), String::new(), (true, 0)), ("the-error-output", "", format!("Fetching...\nError: {quota}\n"), (false, 1))];
    for (shape, out, err, exit) in &shapes {
        // with a second account that can take the chat: the account is used up until agy's time, the chat moves, and
        // the same message goes again; one line, the app's
        crate::accounts::stand_in(true, true);
        let now = paths::now_secs();
        let a = gemini_chat(&format!("replay-gemini-quota-{shape}"));
        gemini_per_message(&a, out, err, *exit);
        {
            let st = a.st.lock().unwrap();
            assert_eq!((st.account, st.session.clone(), st.resent_for_test.len()), (2, None, 1), "{shape}: {:?}", st.log);
            assert_eq!(st.resent_for_test[0].resend, Some(("Make the icon".to_string(), "Make the icon".to_string())), "{shape}");
            assert_eq!(st.log.last().unwrap()["text"], "Your Gemini account ran out of usage (back in about 2 hours). Carrying on with account 2.", "{shape}");
            assert!(!st.log.iter().any(|e| e["kind"] == "error"), "{shape}: {:?}", said(&st.log, "error"));
            assert_eq!(st.log.iter().filter(|e| e["kind"] == "done").count(), 1, "{shape}: the earlier message's; this turn is not over");
            assert!(working(&st), "{shape}: held for the message that goes again");
        }
        let until = crate::accounts::used_until("gemini", 1, now).expect("marked used up");
        assert!((until - now - 7_608.0).abs() < 10.0, "{shape}: {}", until - now);
        // a new Gemini chat now starts on the second account
        assert_eq!(Agent::detached_for_test(&format!("replay-gemini-new-{shape}"), None).turn_account("gemini").0, 2, "{shape}");
        // without a second account everything is as it was: agy's line, once, and the turn is over
        crate::accounts::stand_in(false, false);
        let b = gemini_chat(&format!("replay-gemini-quota-alone-{shape}"));
        gemini_per_message(&b, out, err, *exit);
        let st = b.st.lock().unwrap();
        assert_eq!(said(&st.log, "error"), [quota], "{shape}");
        assert_eq!(st.log.last().unwrap()["kind"], "done", "{shape}");
        assert!(st.resent_for_test.is_empty() && st.account == 1 && !working(&st), "{shape}");
    }
    // a result that failed for another reason, and another error output: said as before, and nothing moves
    crate::accounts::stand_in(true, true);
    let other = format!("{init}{{\"event\":\"result\",\"result\":{{\"conversation_id\":\"{C1}\",\"status\":\"ERROR\",\"error\":{{\"message\":\"Model unavailable\"}},\"usage\":{{}}}}}}\n");
    let c = gemini_chat("replay-gemini-other-failure");
    gemini_per_message(&c, &other, "", (true, 0));
    {
        let st = c.st.lock().unwrap();
        assert_eq!(said(&st.log, "error"), ["Model unavailable"]);
        assert!(st.resent_for_test.is_empty() && st.account == 1);
    }
    let d = gemini_chat("replay-gemini-other-error-output");
    gemini_per_message(&d, "", "Error: something else went wrong\n", (false, 1));
    let st = d.st.lock().unwrap();
    assert_eq!(said(&st.log, "error"), ["Error: something else went wrong\n"]);
    assert!(st.resent_for_test.is_empty() && crate::accounts::used_until("gemini", 1, paths::now_secs()).is_none());
    // the line as agy prints it in its error output, read from there
    assert_eq!(antigravity::quota_line(&format!("warning: x\nError: {quota}\n")).as_deref(), Some(quota));
    assert_eq!(antigravity::quota_line("Error: Please sign in to view available models."), None);
}
