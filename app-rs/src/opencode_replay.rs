//! Real recorded event streams of OpenCode 2.3.2 turns (`app-rs/tests/fixtures/opencode/*.sse`: the app's own calls
//! against `opencode serve`, with the scripted mock model, scrubbed) replayed through `turn_on`: the app's real calls,
//! rules check, event parsing, permission answers and turn ending. Only the server is stood in for: a small HTTP
//! server that answers each call the way OpenCode did and streams the recording as `/api/event`.

use std::{
    path::Path,
    sync::{Arc, Mutex},
};

use serde_json::{Value, json};
use tiny_http::{Header, Response, Server};

use super::*;

/// One call the app made: (method, path, body).
type Seen = Arc<Mutex<Vec<(String, String, Value)>>>;

/// How the stand-in differs from what OpenCode did in the recording.
#[derive(Default, Clone)]
struct Twist {
    /// the event stream is served in these pieces, one per `/api/event` (the last again after that)
    pieces: Vec<String>,
    /// the session reads as busy for this many `/api/session/active` asks
    busy: usize,
    /// the first N `/api/session/active` asks fail instead of answering
    active_fails: usize,
    /// `POST /api/session/<id>/model` is refused
    model_fails: bool,
    /// what `GET /api/session/<id>/permission` lists
    pending: Value,
    /// the session's rules read back changed from the second read on
    tamper: bool,
    /// the session's rules never read back as written
    wrong_rules: bool,
    /// what `GET /api/session` lists (the sessions in a folder)
    listed: Value,
}

/// A stand-in OpenCode serving `sse` as its event stream for session `session`. Returns its port and the calls seen.
fn stand_in(sse: String, session: String) -> (u16, Seen) {
    stand_in_with(sse, session, Twist::default())
}

fn stand_in_with(sse: String, session: String, twist: Twist) -> (u16, Seen) {
    let server = Server::http("127.0.0.1:0").unwrap();
    let port = server.server_addr().to_ip().unwrap().port();
    let seen: Seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        let mut rules = Value::Null;
        let (mut reads, mut streams, mut busy, mut active_fails) = (0, 0, twist.busy, twist.active_fails);
        for mut rq in server.incoming_requests() {
            let mut body = String::new();
            let _ = rq.as_reader().read_to_string(&mut body);
            let body: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            let (method, url) = (rq.method().to_string(), rq.url().to_string());
            let path = url.split('?').next().unwrap_or("").to_string();
            // (a listing's question is in its address: noted in place of a body, for the tests that ask what was asked)
            let noted = if method == "GET" && path == "/api/session" { json!({"query": url.split_once('?').map(|(_, q)| q).unwrap_or("")}) } else { body.clone() };
            log.lock().unwrap().push((method.clone(), path.clone(), noted));
            let json_ok = |v: Value| Response::from_string(v.to_string()).with_header(Header::from_bytes("Content-Type", "application/json").unwrap());
            let at = format!("/api/session/{session}");
            let r = match (method.as_str(), path.as_str()) {
                ("POST", "/api/session") => {
                    rules = body["permissions"].clone();
                    json_ok(json!({"data": {"id": session}}))
                }
                ("PATCH", p) if p == at => {
                    rules = body["permissions"].clone();
                    json_ok(json!({"data": {"id": session}}))
                }
                ("GET", p) if p == at => {
                    reads += 1;
                    let mut shown = rules.clone();
                    if (twist.tamper && reads > 1) || twist.wrong_rules {
                        shown = json!([{"action": "*", "resource": "*", "effect": "allow"}]);
                    }
                    json_ok(json!({"data": {"id": session, "permissions": shown}}))
                }
                ("GET", "/api/session") => json_ok(json!({"data": twist.listed.as_array().cloned().unwrap_or_default()})),
                ("DELETE", p) if p.starts_with("/api/session/") => json_ok(Value::Null).with_status_code(204),
                ("GET", p) if p == format!("{at}/permission") => json_ok(json!({"data": twist.pending.as_array().cloned().unwrap_or_default()})),
                ("GET", "/api/session/active") => {
                    if active_fails > 0 {
                        active_fails -= 1;
                        json_ok(json!({"error": "temporarily unavailable"})).with_status_code(500)
                    } else {
                        let a = if busy > 0 { json!({session.clone(): {}}) } else { json!({}) };
                        busy = busy.saturating_sub(1);
                        json_ok(json!({"data": a}))
                    }
                }
                ("GET", "/api/event") => {
                    let piece = if twist.pieces.is_empty() { sse.clone() } else { twist.pieces[streams.min(twist.pieces.len() - 1)].clone() };
                    streams += 1;
                    Response::from_string(piece).with_header(Header::from_bytes("Content-Type", "text/event-stream").unwrap())
                }
                ("PUT", p) if p.ends_with("/environment") => json_ok(json!({})).with_status_code(204),
                ("POST", p) if p == format!("{at}/model") && twist.model_fails => json_ok(json!({"error": "that model is not available"})).with_status_code(400),
                ("PUT" | "DELETE", p) if p.starts_with("/api/experimental/") => json_ok(json!({"data": true})),
                ("POST", p) if p.starts_with(&at) => json_ok(json!({"data": true})),
                _ => json_ok(json!({"error": "not found"})).with_status_code(404),
            };
            let _ = rq.respond(r);
        }
    });
    (port, seen)
}

fn recording(case: &str) -> (String, String) {
    let text = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("opencode").join(format!("{case}.sse"))).unwrap();
    let session = regex::Regex::new(r"ses_fixture\d+").unwrap().find(&text).unwrap().as_str().to_string();
    (text, session)
}

/// The turn's outputs (as plain strings), how it ended, and the calls the app made.
fn replay(case: &str, resume: bool) -> (Vec<String>, Ended, Vec<(String, String, Value)>) {
    replay_with(case, resume, |_| Twist::default())
}

fn replay_with(case: &str, resume: bool, twist: impl FnOnce(&str) -> Twist) -> (Vec<String>, Ended, Vec<(String, String, Value)>) {
    let (sse, session) = recording(case);
    let twist = twist(&sse);
    let (port, seen) = stand_in_with(sse, session.clone(), twist);
    let conn = Conn { port, auth: "Basic dGVzdA==".into() };
    let dir = crate::paths::test_dir("opencode-replay");
    let spec = Spec {
        agent_id: format!("replay-{case}"),
        title: "Fridae · replay".into(),
        location: dir.clone(),
        project: None,
        servers: json!({}),
        session: resume.then(|| session.clone()),
        model: Some("mock/scripted".into()),
        full: false,
        instructions: "be brief".into(),
        text: "hello".into(),
        toolbox: None,
    };
    let me = Active::default();
    let mut outs = Vec::new();
    let ended = turn_on(&conn, &spec, &me, &mut |o: Out| {
        outs.push(match o {
            Out::Conversation(s) => format!("conversation {s}"),
            Out::Model(m) => format!("model {m}"),
            Out::Tool(t) | Out::ToolArgs(t, _) => format!("tool {t}"),
            Out::ThinkingDelta(t) => format!("thinking_delta {t}"),
            Out::Thinking(t) => format!("thinking {t}"),
            Out::ThinkingTokens(n) => format!("thinking_tokens {n}"),
            Out::TextDelta(t) => format!("text_delta {t}"),
            Out::Text(t) => format!("text {t}"),
            Out::Pictures(p) => format!("pictures {}", p.len()),
            Out::Encoded(p) => format!("encoded {}", p.len()),
            Out::Blocked(b) => format!("blocked {}", b.iter().filter_map(|c| c["name"].as_str()).collect::<Vec<_>>().join(",")),
            Out::Refused(b) => format!("refused {}", b.iter().filter_map(|c| c["command"].as_str()).collect::<Vec<_>>().join(",")),
            Out::Error(e) => format!("error {e}"),
            Out::Failed(e) => format!("failed {e}"),
            Out::Usage(u) => format!("usage {}", u.output),
            Out::Context { used, .. } => format!("context {used}"),
            Out::Compaction { state, .. } => format!("compaction {state}"),
            Out::Commands(c) => format!("commands {}", c.join(",")),
            Out::Starting(p) => format!("starting {p}"),
            Out::Helpers(d, _) => format!("helpers {}", d.display()),
            Out::Finished => "finished".into(),
        })
    });
    let calls = seen.lock().unwrap().clone();
    (outs, ended, calls)
}

fn has(outs: &[String], start: &str) -> bool {
    outs.iter().any(|o| o.starts_with(start))
}

#[test]
fn a_plain_reply() {
    let (outs, ended, calls) = replay("plain", false);
    assert!(ended.err.is_empty() && !ended.killed);
    assert!(has(&outs, "conversation ses_fixture") && outs.contains(&"text OK: hello there".to_string()), "{outs:?}");
    assert!(has(&outs, "usage") && outs.last() == Some(&"finished".to_string()), "{outs:?}");
    // the app's calls, in order: a new session with the rules, the rules read back, the environment, the
    // instructions, the event stream, then the message
    let order: Vec<String> = calls.iter().map(|(m, p, _)| format!("{m} {}", p.split('/').take(3).collect::<Vec<_>>().join("/"))).collect();
    let pos = |s: &str| order.iter().position(|o| o.starts_with(s)).unwrap_or_else(|| panic!("{s} not in {order:?}"));
    assert!(pos("POST /api/session") < pos("GET /api/session"));
    assert!(pos("GET /api/event") < calls.iter().position(|(_, p, _)| p.ends_with("/prompt")).unwrap());
    assert!(calls.iter().any(|(m, p, b)| m == "PUT" && p.ends_with("/environment") && b["variables"].as_object().is_some_and(|v| !v.keys().any(|k| k.starts_with("OPENCODE_")))));
    let d_pos = outs.iter().position(|o| o.starts_with("text_delta OK: hello there"));
    let t_pos = outs.iter().position(|o| o == "text OK: hello there");
    assert!(matches!((d_pos, t_pos), (Some(d), Some(t)) if d < t), "streamed delta arrives before completed text: {outs:?}");
}

#[test]
fn a_resumed_session_gets_this_turns_rules_written_over() {
    let (outs, ended, calls) = replay("resumed", true);
    assert!(ended.err.is_empty());
    assert!(outs.contains(&"text OK: and again".to_string()), "{outs:?}");
    assert!(calls.iter().any(|(m, p, b)| m == "PATCH" && p.starts_with("/api/session/ses_fixture") && b["permissions"].is_array()));
    assert!(!calls.iter().any(|(m, p, _)| m == "POST" && p == "/api/session"), "no new session");
}

#[test]
fn a_tool_call() {
    let (outs, ended, _) = replay("tool", false);
    assert!(ended.err.is_empty());
    assert!(outs.iter().any(|o| o == "tool run_command"), "OpenCode's shell named as the app shows it: {outs:?}");
    assert!(outs.iter().any(|o| o.starts_with("text RESULT:")), "{outs:?}");
}

#[test]
fn a_refused_command_is_answered_and_shown() {
    let _held = crate::paths::ALLOWED_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _ = crate::paths::set_allowed(&["whoami".to_string()], false);
    let (outs, ended, calls) = replay("refused", false);
    assert!(ended.err.is_empty());
    assert!(outs.contains(&"blocked whoami".to_string()), "{outs:?}");
    let reply = calls.iter().find(|(_, p, _)| p.contains("/permission/")).expect("the request was answered");
    assert_eq!(reply.2["decision"], "reject");
    assert!(reply.2["message"].as_str().unwrap().contains("whoami"));
}

#[test]
fn a_failed_turn_and_a_usage_limit() {
    let (outs, ended, _) = replay("failed", false);
    assert!(ended.err.is_empty(), "the turn ran; its end event says it failed");
    assert!(outs.iter().any(|o| o.starts_with("failed ") && o.contains("Model unavailable")), "{outs:?}");
    let (outs, _, _) = replay("limit", false);
    assert!(outs.iter().any(|o| o.starts_with("failed Free usage limit reached") && o.contains("resets in about 12 hours")), "{outs:?}");
}

/// The permission request of the "refused" recording.
fn asked_request(sse: &str) -> Value {
    let line = sse.lines().find(|l| l.contains("\"permission.asked\"")).unwrap();
    serde_json::from_str::<Value>(line.trim_start_matches("data: ")).unwrap()["data"].clone()
}

#[test]
fn an_allowed_command_runs_only_while_the_rules_read_back_as_written() {
    let _held = crate::paths::ALLOWED_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _ = crate::paths::set_allowed(&["whoami".to_string()], true);
    // rules intact: answered "once", and the rules were read again before it and at the end
    let (_, ended, calls) = replay("refused", false);
    assert!(ended.err.is_empty() && !ended.killed);
    let reply = calls.iter().position(|(_, p, _)| p.contains("/permission/")).expect("answered");
    assert_eq!(calls[reply].2["decision"], "once");
    let reads: Vec<usize> = calls.iter().enumerate().filter(|(_, (m, p, _))| m == "GET" && p.starts_with("/api/session/ses_") && !p.contains("/permission")).map(|(i, _)| i).collect();
    assert!(reads.len() >= 3 && reads[1] < reply && *reads.last().unwrap() > reply, "{reads:?} {reply}");
    // rules changed behind the app's back: nothing is let run, OpenCode is ended, the chat says why
    let (outs, ended, calls) = replay_with("refused", false, |_| Twist { tamper: true, ..Default::default() });
    let _ = crate::paths::set_allowed(&["whoami".to_string()], false);
    assert!(ended.killed, "the server is ended");
    assert!(!calls.iter().any(|(_, p, b)| p.contains("/permission/") && b["decision"] == "once"), "never answered once");
    assert!(outs.iter().any(|o| o.starts_with("error This chat's rules in OpenCode")), "{outs:?}");
}

#[test]
fn a_program_that_reads_other_processes_environment_is_never_let_run() {
    let _held = crate::paths::ALLOWED_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let allowed = vec!["ps".to_string(), "git".to_string()];
    let d = decide("shell", &["ps eww -ax".to_string()], &allowed);
    assert!(!d.once && d.blocked.is_empty(), "refused, and no card offers to allow it");
    assert!(d.message.contains("ps"));
    let d = decide("shell", &["git status | ps -E".to_string()], &allowed);
    assert!(!d.once && d.blocked.is_empty());
    // the whole command the call was given is checked too, not only what the request lists
    let mut turn = Turn::new("x", &json!({}), None);
    let s = "ses_1";
    turn.feed(s, &json!({"type": "session.tool.input.started", "data": {"sessionID": s, "id": "c1", "name": "shell"}}));
    turn.feed(s, &json!({"type": "session.tool.called", "data": {"sessionID": s, "id": "c1", "input": {"command": "git status; ./git"}}}));
    let step = turn.feed(s, &json!({"type": "permission.asked", "data": {"sessionID": s, "id": "per_1", "action": "shell", "resources": ["git status"], "source": {"type": "tool", "id": "c1"}}}));
    let ask = step.ask.unwrap();
    assert!(ask.resources.contains(&"git status; ./git".to_string()));
    assert!(!decide(&ask.action, &ask.resources, &allowed).once);
}

#[test]
fn a_request_asked_while_the_stream_was_down_is_answered_after_it_is_back() {
    let _held = crate::paths::ALLOWED_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _ = crate::paths::set_allowed(&["whoami".to_string()], false);
    let (outs, ended, calls) = replay_with("refused", false, |sse| {
        // the stream drops just before the request; the session is still busy; the request is pending; the reopened
        // stream carries the rest
        let cut = sse.find("\"permission.asked\"").map(|i| sse[..i].rfind("data: ").unwrap()).unwrap();
        let rest: String = sse[cut..].lines().filter(|l| !l.contains("\"permission.asked\"")).collect::<Vec<_>>().join("\n") + "\n";
        Twist { pieces: vec![sse[..cut].to_string(), rest], busy: 1, pending: json!([asked_request(sse)]), ..Default::default() }
    });
    assert!(ended.err.is_empty(), "{}", ended.err);
    assert!(outs.contains(&"blocked whoami".to_string()), "{outs:?}");
    assert!(calls.iter().any(|(m, p, _)| m == "GET" && p.ends_with("/permission")), "pending requests listed");
    assert!(calls.iter().any(|(_, p, b)| p.contains("/permission/per_") && b["decision"] == "reject"), "and answered");
}

#[test]
fn warm_mcp_servers_are_reused_across_turns_and_diffed_on_change() {
    let (sse, session) = recording("plain");
    let (port, seen) = stand_in(sse, session.clone());
    let conn = Conn { port, auth: "Basic dGVzdA==".into() };
    let loc = crate::paths::test_dir("opencode-warm-mcp");
    let mut spec = Spec {
        agent_id: "replay-warm".into(),
        title: "x".into(),
        location: loc.clone(),
        project: None,
        servers: json!({"rbxkit": {"command": "python3", "args": ["x.py"]}, "web": {"command": "fridae-mcp-web", "args": []}}),
        session: None,
        model: Some("mock/scripted".into()),
        full: false,
        instructions: "x".into(),
        text: "x".into(),
        toolbox: None,
    };
    let me = Active::default();
    // Turn 1: registers both MCPs + sends environment once.
    assert!(turn_on(&conn, &spec, &me, &mut |_| {}).err.is_empty());
    let calls1 = std::mem::take(&mut *seen.lock().unwrap());
    assert_eq!(calls1.iter().filter(|(m, p, _)| m == "PUT" && p.starts_with("/api/experimental/mcp/")).count(), 2);
    assert_eq!(calls1.iter().filter(|(m, p, _)| m == "DELETE" && p.starts_with("/api/experimental/mcp/")).count(), 0);
    assert!(calls1.iter().any(|(m, p, _)| m == "PUT" && p.ends_with("/environment")));

    // Turn 2 (resumed, identical config): 0 MCP PUT/DELETE, 0 PUT /environment, 0 POST /model.
    spec.session = Some(session);
    assert!(turn_on(&conn, &spec, &me, &mut |_| {}).err.is_empty());
    let calls2 = std::mem::take(&mut *seen.lock().unwrap());
    assert_eq!(calls2.iter().filter(|(m, p, _)| matches!(m.as_str(), "PUT" | "DELETE") && p.starts_with("/api/experimental/mcp/")).count(), 0, "{calls2:?}");
    assert!(!calls2.iter().any(|(m, p, _)| m == "PUT" && p.ends_with("/environment")));
    assert!(!calls2.iter().any(|(m, p, _)| m == "POST" && p.ends_with("/model")));

    // Turn 3 (removed `web`, kept `rbxkit` unchanged): only 1 DELETE, 0 PUT.
    spec.servers = json!({"rbxkit": {"command": "python3", "args": ["x.py"]}});
    assert!(turn_on(&conn, &spec, &me, &mut |_| {}).err.is_empty());
    let calls3 = std::mem::take(&mut *seen.lock().unwrap());
    assert_eq!(calls3.iter().filter(|(m, p, _)| m == "PUT" && p.starts_with("/api/experimental/mcp/")).count(), 0);
    assert_eq!(calls3.iter().filter(|(m, p, _)| m == "DELETE" && p.starts_with("/api/experimental/mcp/")).count(), 1);
    clear_server_caches(port);
}

type Calls = Vec<(String, String, Value)>;

/// Serialises tests that call `write_only_on` so they do not contend on process-global `WRITER_SETUP.try_lock()`
/// (especially on Windows where connecting to port 1 holds `WRITER_SETUP` for ~2 s during TCP SYN retries) or `WRITING`.
static WRITER_TEST_LOCK: Mutex<()> = Mutex::new(());

fn writers_folder() -> std::path::PathBuf {
    crate::paths::test_dir("opencode-writers")
}

/// A writer (`write_only_on`) against the stand-in serving `case`: what it gave back, and the calls it made.
fn written(case: &str, twist: impl FnOnce(&str) -> Twist, cancelled: bool) -> (Result<String, crate::compact::Failed>, crate::usage::Turn, Calls) {
    let (sse, session) = recording(case);
    let twist = twist(&sse);
    let (port, seen) = stand_in_with(sse, session, twist);
    let conn = Conn { port, auth: "Basic dGVzdA==".into() };
    let cancel = AtomicBool::new(cancelled);
    let out = write_only_on(&conn, "mock/scripted", "Summarise: the user wants a door.", &cancel, &writers_folder());
    let calls = seen.lock().unwrap().clone();
    match out {
        Ok(w) => (Ok(w.text), w.usage, calls),
        Err(e) => (Err(e), Default::default(), calls),
    }
}

fn called(calls: &[(String, String, Value)], method: &str, end: &str) -> bool {
    calls.iter().any(|(m, p, _)| m == method && p.ends_with(end))
}

#[test]
fn a_writer_is_a_session_that_may_do_nothing_gets_the_text_once_and_is_removed() {
    let _held = WRITER_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (out, used, calls) = written("plain", |_| Twist::default(), false);
    assert_eq!(out, Ok("OK: hello there".to_string()), "what the model wrote");
    assert!(used.total() > 0, "and what writing it used, for the usage record");
    // the session: every permission denied and nothing else, in the writers' own folder, under the writer's title
    let made = calls.iter().find(|(m, p, _)| m == "POST" && p == "/api/session").expect("a session of its own");
    assert_eq!(made.2["permissions"], json!([{"action": "*", "resource": "*", "effect": "deny"}]));
    assert_eq!(made.2["title"], WRITER_TITLE);
    assert!(made.2["location"]["directory"].as_str().is_some_and(|d| d.ends_with("opencode-writers")));
    assert_eq!(made.2["model"], json!({"providerID": "mock", "id": "scripted"}));
    // its rules are read back before anything is sent; the text goes once; then the session is removed
    let pos = |m: &str, end: &str| calls.iter().position(|(cm, p, _)| cm == m && p.ends_with(end)).unwrap_or_else(|| panic!("{m} …{end} not in {calls:?}"));
    let session = calls.iter().find(|(m, p, _)| m == "GET" && p.starts_with("/api/session/ses_fixture")).map(|(_, p, _)| p.clone()).expect("read back");
    assert!(pos("POST", "/api/session") < pos("GET", &session) && pos("GET", &session) < pos("POST", "/prompt") && pos("POST", "/prompt") < pos("DELETE", &session));
    assert_eq!(calls.iter().filter(|(_, p, _)| p.ends_with("/prompt")).count(), 1);
    assert_eq!(calls.iter().find(|(_, p, _)| p.ends_with("/prompt")).unwrap().2["text"], "Summarise: the user wants a door.");
    // nothing a chat's turn gets: no tool servers, no environment for commands, no standing instructions
    assert!(!calls.iter().any(|(m, _, _)| m == "PUT" || m == "PATCH"), "{calls:?}");
    // and it is no longer among the writers at work
    assert!(!WRITING.lock().unwrap().iter().any(|w| session.ends_with(w.as_str())));
}

#[test]
fn a_writer_that_fails_or_does_anything_but_write_gives_nothing_and_is_removed_all_the_same() {
    let _held = WRITER_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let removed = |calls: &[(String, String, Value)]| calls.iter().any(|(m, p, _)| m == "DELETE" && p.starts_with("/api/session/ses_fixture"));
    let models = |why: &str| Err(crate::compact::Failed { why: why.to_string(), server: false });
    // the model cannot be used (here: the free limit, as OpenCode really says it): the reason, and it is the
    // model's failure, so the next model is tried
    let (out, _, calls) = written("limit", |_| Twist::default(), false);
    assert!(out.as_ref().is_err_and(|e| e.why.starts_with("Free usage limit reached") && !e.server), "{out:?}");
    assert!(removed(&calls));
    // a model that calls a tool: ended there, never answered, nothing of what it wrote is used
    let (out, _, calls) = written("tool", |_| Twist::default(), false);
    assert_eq!(out, models("The model tried to use a tool instead of writing."));
    assert!(called(&calls, "POST", "/interrupt") && removed(&calls));
    // one that asks to run something: the same (nothing is ever answered "once")
    let (out, _, calls) = written("refused", |_| Twist::default(), false);
    assert_eq!(out, models("The model tried to use a tool instead of writing."));
    assert!(!calls.iter().any(|(_, p, _)| p.contains("/permission/")) && removed(&calls));
    // rules that do not read back as written: nothing is sent
    let (out, _, calls) = written("plain", |_| Twist { wrong_rules: true, ..Default::default() }, false);
    assert!(out.is_err_and(|e| e.why.contains("did not take the writer's rules")));
    assert!(!called(&calls, "POST", "/prompt") && removed(&calls));
    // given up on before it began (its time was up while the server started): nothing is sent
    let (out, _, calls) = written("plain", |_| Twist::default(), true);
    assert!(out.is_err());
    assert!(!called(&calls, "POST", "/prompt") && removed(&calls));
    // the stream ends before the answer: interrupted, removed; that is the server's failure, not the model's, so
    // OpenCode's other models are not asked either
    let (out, _, calls) = written("plain", |sse| Twist { pieces: vec![sse[..sse.find("\"session.text.ended\"").map(|i| sse[..i].rfind("data: ").unwrap()).unwrap()].to_string()], ..Default::default() }, false);
    assert_eq!(out, Err(crate::compact::Failed { why: "OpenCode's event stream ended before it had answered.".to_string(), server: true }));
    assert!(called(&calls, "POST", "/interrupt") && removed(&calls));
    // a server that does not answer at all: the server's failure too
    let nobody = Conn { port: 1, auth: "Basic dGVzdA==".into() };
    let out = write_only_on(&nobody, "mock/scripted", "x", &AtomicBool::new(false), &writers_folder());
    assert!(out.is_err_and(|e| e.server));
}

#[test]
fn writers_left_behind_are_removed_by_the_next_and_nothing_else_is() {
    let _held = WRITER_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let folder = writers_folder();
    let here = json!({"directory": folder});
    let long_ago = 1_000_000.0;
    let just_now = crate::paths::now_secs() * 1000.0 - 5_000.0;
    WRITING.lock().unwrap().push("ses_at_work".to_string());
    let left = json!([
        {"id": "ses_left_behind", "title": WRITER_TITLE, "location": here, "time": {"created": long_ago}},
        {"id": "ses_not_a_writer", "title": "Fridae \u{b7} A chat", "location": here, "time": {"created": long_ago}},
        {"id": "ses_elsewhere", "title": WRITER_TITLE, "location": {"directory": "/games/a"}, "time": {"created": long_ago}},
        {"id": "ses_no_folder_said", "title": WRITER_TITLE, "time": {"created": long_ago}},
        {"id": "ses_young", "title": WRITER_TITLE, "location": here, "time": {"created": just_now}},
        {"id": "ses_no_time", "title": WRITER_TITLE, "location": here},
        {"id": "ses_at_work", "title": WRITER_TITLE, "location": here, "time": {"created": long_ago}},
    ]);
    let (out, _, calls) = written("plain", |_| Twist { listed: left, ..Default::default() }, false);
    WRITING.lock().unwrap().retain(|w| w != "ses_at_work");
    assert!(out.is_ok());
    // the server is asked for the writers' folder only, by the parameter it knows (`directory=`: one it does not
    // know lists every session), before the writer's own session is made
    let listing = calls.iter().position(|(m, p, _)| m == "GET" && p == "/api/session").expect("the writers' folder is looked at");
    let asked = calls[listing].2["query"].as_str().unwrap().to_string();
    assert!(asked.split('&').any(|q| q == format!("directory={}", quote(&folder.display().to_string()))), "{asked}");
    assert!(listing < calls.iter().position(|(m, p, _)| m == "POST" && p == "/api/session").unwrap());
    // only a writer's session, in that folder by its own word, old, and not at work in this app
    let deleted: Vec<&str> = calls.iter().filter(|(m, p, _)| m == "DELETE" && !p.contains("ses_fixture")).map(|(_, p, _)| p.rsplit('/').next().unwrap()).collect();
    assert_eq!(deleted, ["ses_left_behind"]);
}

#[test]
fn the_writers_are_the_plans_models_of_three_families_and_never_anything_else() {
    let ids = |list: &str| -> Vec<String> { list.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect() };
    // the list has not arrived: the names the user gave (the call itself tells)
    assert_eq!(writers_from(&[]), WRITERS);
    // listed as named: those, in the user's order, whatever order OpenCode lists them in
    let listed = ids("opencode-go/glm-5.3\nopencode-go/beam-free\nopencode-go/glm-5.3-flash\nopencode-go/claude-haiku-5-5\nopencode-go/deepseek-v4.1-flash\nopencode/big-pickle");
    assert_eq!(writers_from(&listed), WRITERS);
    // the plan lists them under newer names: the family's listed member, under opencode-go/ only
    let renamed = ids("opencode/deepseek-v4.1-flash-free\nopencode/glm-5.3\nopencode-go/deepseek-v4-pro\nopencode-go/deepseek-v5-flash\nopencode-go/glm-6-flash\nopencode-go/glm-6\nopencode-go/glm-6-flash-free");
    assert_eq!(writers_from(&renamed), ["opencode-go/deepseek-v5-flash", "opencode-go/glm-6-flash", "opencode-go/glm-6"]);
    // one family is gone: the others, still in order
    assert_eq!(writers_from(&ids("opencode-go/glm-5.3\nopencode-go/kimi-k3")), ["opencode-go/glm-5.3"]);
    // nothing of the plan (signed in to an account without it): nobody, never a free or a per-use model
    assert!(writers_from(&ids("opencode/big-pickle\nopencode/deepseek-v4.1-flash-free\nopencode/glm-5.3\nanthropic/claude-haiku-5-5\nopencode-go/beam-free")).is_empty());
    for id in writers_from(&listed).iter().chain(&writers_from(&renamed)) {
        assert!(id.starts_with("opencode-go/") && !id.ends_with("-free"), "{id}");
    }
}

#[test]
fn a_refused_model_switch_fails_the_turn_and_is_retried_instead_of_cached() {
    let (sse, session) = recording("plain");
    let (port, seen) = stand_in_with(sse, session.clone(), Twist { model_fails: true, ..Default::default() });
    clear_server_caches(port);
    let conn = Conn { port, auth: "Basic dGVzdA==".into() };
    let spec = Spec {
        agent_id: "replay-model".into(),
        title: "x".into(),
        location: crate::paths::test_dir("opencode-model"),
        project: None,
        servers: json!({}),
        session: Some(session),
        model: Some("mock/other".into()),
        full: false,
        instructions: "x".into(),
        text: "x".into(),
        toolbox: None,
    };
    let me = Active::default();
    let mut outs = Vec::new();
    let ended = turn_on(&conn, &spec, &me, &mut |o: Out| outs.push(o));
    assert!(!ended.err.is_empty(), "a failed model switch is reported");
    assert!(!outs.iter().any(|o| matches!(o, Out::Model(_))), "the new model is not shown as if it were in use");
    let first = std::mem::take(&mut *seen.lock().unwrap());
    assert_eq!(first.iter().filter(|(m, p, _)| m == "POST" && p.ends_with("/model")).count(), 1);

    // The next turn retries the switch rather than trusting a cache that says it already happened.
    let ended2 = turn_on(&conn, &spec, &me, &mut |_| {});
    assert!(!ended2.err.is_empty());
    let second = std::mem::take(&mut *seen.lock().unwrap());
    assert_eq!(second.iter().filter(|(m, p, _)| m == "POST" && p.ends_with("/model")).count(), 1);
    clear_server_caches(port);
}

#[test]
fn reconnecting_retries_a_transient_active_sessions_failure() {
    let (sse, session) = recording("plain");
    let (port, _seen) = stand_in_with(sse, session.clone(), Twist { active_fails: 1, ..Default::default() });
    let conn = Conn { port, auth: "Basic dGVzdA==".into() };
    let Some((_events, busy)) = reconnect(&conn, &session) else {
        panic!("reconnect gave up after one transient active_sessions failure");
    };
    assert!(!busy);
}
