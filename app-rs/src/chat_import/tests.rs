use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use rusqlite::Connection;
use serde_json::{Value, json};

use super::*;

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fridae-import-{name}-{}-{}", std::process::id(), paths::random_hex(1)));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn lines(path: &Path, rows: &[Value]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, rows.iter().map(|r| format!("{r}\n")).collect::<String>()).unwrap();
}

fn told(events: &[Value]) -> Vec<(String, String)> {
    let shown = |e: &Value| match e["kind"].as_str().unwrap() {
        "tool" => e["detail"].as_str().or(e["label"].as_str()).unwrap_or("").to_string(),
        "tool_out" => e["tail"].as_str().unwrap_or("").to_string(),
        _ => e["text"].as_str().unwrap_or("").to_string(),
    };
    events.iter().map(|e| (e["kind"].as_str().unwrap().to_string(), shown(e))).collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

fn roots(dir: &Path) -> Roots {
    Roots { claude: dir.join("claude"), codex: dir.join("codex"), t3: dir.join("t3"), opencode: dir.join("opencode"), gemini: dir.join("gemini") }
}

const S1: &str = "11111111-1111-4111-8111-111111111111";
const S2: &str = "22222222-2222-4222-8222-222222222222";

fn claude_row(kind: &str, uuid: &str, parent: Option<&str>, content: Value) -> Value {
    json!({"type": kind, "uuid": uuid, "parentUuid": parent, "sessionId": S1, "cwd": "C:\\work\\game", "entrypoint": "claude-desktop", "timestamp": "2026-12-01T10:00:00Z", "message": {"role": kind, "content": content}})
}

fn claude_chat() -> Vec<Value> {
    let mut hidden = claude_row("user", "a0", None, json!("hidden"));
    hidden["isMeta"] = json!(true);
    let mut peer = claude_row("user", "a6", Some("a5"), json!("<task-notification>x</task-notification>"));
    peer["origin"] = json!({"kind": "task-notification"});
    vec![
        json!({"type": "api-request-blob", "uuid": "zz", "sessionId": S1, "message": {"role": "user", "content": "not this"}}),
        hidden,
        claude_row("user", "a1", Some("a0"), json!("<system-reminder>quiet</system-reminder>Build the door")),
        claude_row("assistant", "a2", Some("a1"), json!([{"type": "thinking", "thinking": "hm"}, {"type": "text", "text": "Looking."}])),
        claude_row("assistant", "a3", Some("a2"), json!([{"type": "tool_use", "id": "t1", "name": "Bash", "input": {"command": "ls"}}])),
        claude_row("user", "a4", Some("a3"), json!([{"type": "tool_result", "tool_use_id": "t1", "content": "door.lua"}])),
        claude_row("assistant", "a5", Some("a4"), json!([{"type": "text", "text": "Done."}])),
        peer,
        json!({"type": "ai-title", "aiTitle": "Build a door", "sessionId": S1}),
    ]
}

#[test]
fn a_claude_chat_is_read_without_the_apps_own_messages() {
    let dir = folder("claude");
    let r = roots(&dir);
    let file = r.claude.join("projects/C--work-game").join(format!("{S1}.jsonl"));
    lines(&file, &claude_chat());
    let list = claude_code::list(&r.claude);
    assert_eq!(list.len(), 1);
    assert_eq!((list[0].name.as_str(), list[0].origin.as_str(), list[0].project.as_deref()), ("Build a door", "Claude desktop app", Some("C:\\work\\game")));
    assert_eq!(list[0].updated, 1_796_119_200.0);
    let events = claude_code::load(&list[0]).unwrap();
    assert_eq!(told(&events), pairs(&[("user", "Build the door"), ("text", "Looking."), ("tool", "ls"), ("tool_out", "door.lua"), ("text", "Done."), ("done", "")]));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_rewound_claude_message_and_its_answers_are_left_out() {
    let dir = folder("rewind");
    let r = roots(&dir);
    lines(
        &r.claude.join("projects/x").join(format!("{S1}.jsonl")),
        &[
            claude_row("user", "b1", None, json!("first")),
            claude_row("assistant", "b2", Some("b1"), json!([{"type": "text", "text": "one"}])),
            claude_row("user", "b3", Some("b2"), json!("wrong turn")),
            claude_row("assistant", "b4", Some("b3"), json!([{"type": "text", "text": "wrong answer"}])),
            claude_row("user", "b5", Some("b2"), json!("right turn")),
            claude_row("assistant", "b6", Some("b5"), json!([{"type": "text", "text": "right answer"}])),
        ],
    );
    let events = claude_code::load(&claude_code::list(&r.claude)[0]).unwrap();
    assert_eq!(told(&events), pairs(&[("user", "first"), ("text", "one"), ("done", ""), ("user", "right turn"), ("text", "right answer"), ("done", "")]));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn commands_and_wrappers_are_shown_as_typed() {
    assert_eq!(claude_code::said("<command-message>go</command-message><command-name>/goal</command-name><command-args>ship it</command-args>"), "/goal ship it");
    assert_eq!(claude_code::said("<local-command-stdout>x\ny</local-command-stdout>"), "");
    assert_eq!(claude_code::said("[Request interrupted by user]"), "");
    assert_eq!(claude_code::said("a <b> c"), "a <b> c");
    assert_eq!(claude_code::said("<artifact-view-context artifact=\"1\">\n{}\n</artifact-view-context>\nmake it blue"), "make it blue");
    assert_eq!(claude_code::said("<wake reason=\"mention\">x</wake>"), "");
    assert_eq!(codex::said("<in-app-browser-context source=\"a\">\nx\n</in-app-browser-context>\n\n## My request:\nlook at this"), "look at this");
    assert_eq!(codex::said("what does <in-app-browser-context>x</in-app-browser-context> do"), "what does <in-app-browser-context>x</in-app-browser-context> do");
}

#[test]
fn chats_fridae_started_are_not_offered() {
    let dir = folder("own");
    let r = roots(&dir);
    lines(&r.claude.join("projects/x").join(format!("{S1}.jsonl")), &[claude_row("user", "c1", None, json!("hello <fridae_now>\nx</fridae_now>"))]);
    assert!(claude_code::list(&r.claude).is_empty());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_claude_copy_gets_its_own_id_and_leaves_the_original_alone() {
    let dir = folder("copy");
    let file = dir.join(format!("{S1}.jsonl"));
    lines(&file, &claude_chat());
    let before = fs::read(&file).unwrap();
    let n = crate::carry::copy_of("claude", S1, &file).unwrap();
    let text = String::from_utf8(n.files[0].data.clone()).unwrap();
    assert_ne!(n.session, S1);
    assert_eq!(n.files[0].path, format!("{}.jsonl", n.session));
    assert!(text.contains(&n.session) && !text.contains(&format!("\"sessionId\":\"{S1}\"")) && !text.contains("not this") && text.contains("Build the door"));
    assert_eq!(fs::read(&file).unwrap(), before);
    assert!(crate::carry::copy_of("claude", S2, &file).is_none());
    assert!(crate::carry::copy_of("opencode", S1, &file).is_none());
    let _ = fs::remove_dir_all(dir);
}

fn meta(id: &str, more: Value) -> Value {
    let mut p = json!({"id": id, "session_id": id, "cwd": "/work/app", "originator": "Codex Desktop", "source": "vscode", "thread_source": "user"});
    p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    json!({"type": "session_meta", "payload": p})
}

fn item(item: Value) -> Value {
    json!({"timestamp": "2026-12-01T10:00:00Z", "type": "event_msg", "payload": {"type": "item_completed", "thread_id": S1, "item": item}})
}

fn rollout(root: &Path, id: &str) -> PathBuf {
    root.join("sessions/2026/12/01").join(format!("rollout-2026-12-01T10-00-00-{id}.jsonl"))
}

fn codex_items() -> Vec<Value> {
    vec![
        meta(S1, json!({})),
        json!({"type": "response_item", "payload": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "<environment_context>x"}]}}),
        item(json!({"type": "UserMessage", "id": "u", "content": [{"type": "text", "text": "Fix the build"}]})),
        json!({"type": "response_item", "payload": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "Fix the build"}]}}),
        item(json!({"type": "CommandExecution", "id": "c", "command": ["bash", "-lc", "make"], "parsed_cmd": [{"type": "unknown", "cmd": "make"}], "aggregated_output": "boom", "exit_code": 2, "status": "failed"})),
        item(json!({"type": "AgentMessage", "id": "a", "content": [{"type": "Text", "text": "Fixed."}]})),
        json!({"type": "response_item", "payload": {"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": "Fixed."}]}}),
    ]
}

#[test]
fn a_codex_thread_is_read_once_and_helpers_are_left_out() {
    let dir = folder("codex");
    let r = roots(&dir);
    lines(&rollout(&r.codex, S1), &codex_items());
    lines(&rollout(&r.codex, S2), &[meta(S2, json!({"source": {"subagent": {"other": "guardian"}}, "thread_source": "guardian_review"})), item(json!({"type": "UserMessage", "content": [{"text": "review"}]}))]);
    lines(&r.codex.join("session_index.jsonl"), &[json!({"id": S1, "thread_name": "Build fix", "updated_at": "2026-10-01T10:00:00Z"})]);
    let list = codex::list(&r.codex);
    assert_eq!(list.len(), 1);
    assert_eq!((list[0].name.as_str(), list[0].origin.as_str(), list[0].updated), ("Build fix", "ChatGPT desktop app", 1_796_119_200.0));
    let events = codex::load(&r.codex, &list[0]).unwrap();
    assert_eq!(told(&events), pairs(&[("user", "Fix the build"), ("tool", "make"), ("tool_out", "boom"), ("text", "Fixed."), ("done", "")]));
    assert_eq!(events[2]["error"], true);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn an_older_codex_thread_is_read_from_its_raw_records() {
    let dir = folder("codex-old");
    let r = roots(&dir);
    lines(
        &rollout(&r.codex, S1),
        &[
            meta(S1, json!({"originator": "codex_cli_rs", "source": "cli"})),
            json!({"type": "event_msg", "payload": {"type": "user_message", "message": "List files"}}),
            json!({"type": "response_item", "payload": {"type": "message", "role": "user", "content": [{"text": "List files"}]}}),
            json!({"type": "response_item", "payload": {"type": "function_call", "name": "shell", "arguments": "{\"command\":[\"ls\",\"-a\"]}", "call_id": "k"}}),
            json!({"type": "response_item", "payload": {"type": "function_call_output", "call_id": "k", "output": "{\"output\":\"a.txt\"}"}}),
            json!({"type": "response_item", "payload": {"type": "message", "role": "assistant", "content": [{"text": "One file."}]}}),
        ],
    );
    let list = codex::list(&r.codex);
    assert_eq!((list[0].name.as_str(), list[0].origin.as_str()), ("List files", "Codex CLI"));
    let events = codex::load(&r.codex, &list[0]).unwrap();
    assert_eq!(told(&events), pairs(&[("user", "List files"), ("tool", "ls -a"), ("tool_out", "a.txt"), ("text", "One file."), ("done", "")]));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_forked_codex_thread_starts_with_what_it_was_forked_from() {
    let dir = folder("codex-fork");
    let r = roots(&dir);
    let base = codex_items();
    let end: usize = base.iter().map(|v| v.to_string().len() + 1).sum();
    let mut longer = base.clone();
    longer.push(item(json!({"type": "UserMessage", "content": [{"text": "after the fork"}]})));
    lines(&rollout(&r.codex, S1), &longer);
    lines(&rollout(&r.codex, S2), &[meta(S2, json!({"history_base": {"thread_id": S1, "end_byte_offset": end}})), item(json!({"type": "UserMessage", "content": [{"text": "another way"}]}))]);
    let list = codex::list(&r.codex);
    let fork = list.iter().find(|f| f.id == S2).unwrap();
    let said: Vec<String> = codex::load(&r.codex, fork).unwrap().iter().filter(|e| e["kind"] == "user").map(|e| e["text"].as_str().unwrap().to_string()).collect();
    assert_eq!(said, ["Fix the build", "another way"]);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_codex_copy_is_filed_under_its_day_with_a_new_id() {
    let dir = folder("codex-copy");
    let file = rollout(&dir, S1);
    lines(&file, &codex_items());
    let n = crate::carry::copy_of("chatgpt", S1, &file).unwrap();
    assert_eq!(n.files[0].path, format!("sessions/2026/12/01/rollout-2026-12-01T10-00-00-{}.jsonl", n.session));
    let text = String::from_utf8(n.files[0].data.clone()).unwrap();
    assert!(!text.contains(S1) && text.contains(&format!("\"id\":\"{}\"", n.session)));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_compressed_file_of_two_frames_is_read_whole() {
    let dir = folder("zstd");
    let frame = |text: &str| {
        let mut out = vec![0x28, 0xB5, 0x2F, 0xFD, 0x20, text.len() as u8];
        out.extend_from_slice(&(((text.len() as u32) << 3) | 1).to_le_bytes()[..3]);
        out.extend_from_slice(text.as_bytes());
        out
    };
    let path = dir.join("two.jsonl.zst");
    let mut f = fs::File::create(&path).unwrap();
    f.write_all(&frame("one\ntw")).unwrap();
    f.write_all(&frame("o\nthree\n")).unwrap();
    drop(f);
    let mut got = Vec::new();
    each_line(&path, usize::MAX, |l| {
        got.push(String::from_utf8(l.to_vec()).unwrap());
        true
    })
    .unwrap();
    assert_eq!(got, ["one\n", "two\n", "three\n"]);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn t3_threads_come_with_their_folder_and_the_session_behind_them() {
    let dir = folder("t3");
    let r = roots(&dir);
    lines(&r.claude.join("projects/x").join(format!("{S1}.jsonl")), &claude_chat());
    fs::create_dir_all(r.t3.join("userdata")).unwrap();
    let c = Connection::open(r.t3.join("userdata/statev2.sqlite")).unwrap();
    c.execute_batch(
        "CREATE TABLE projection_projects (project_id TEXT, workspace_root TEXT);
         CREATE TABLE orchestration_v2_projection_threads (thread_id TEXT, project_id TEXT, title TEXT, default_provider TEXT, active_provider_thread_id TEXT, updated_at TEXT, deleted_at TEXT, payload_json TEXT);
         CREATE TABLE orchestration_v2_projection_provider_threads (provider_thread_id TEXT, payload_json TEXT);
         CREATE TABLE orchestration_v2_projection_messages (thread_id TEXT, role TEXT, created_at TEXT, payload_json TEXT);
         CREATE TABLE orchestration_v2_projection_turn_items (turn_item_id TEXT, thread_id TEXT, ordinal INTEGER, type TEXT, payload_json TEXT);
         INSERT INTO projection_projects VALUES ('p', '/work/site');",
    )
    .unwrap();
    let thread = |id: &str, payload: Value| c.execute("INSERT INTO orchestration_v2_projection_threads VALUES (?1, 'p', 'Site', 'claudeAgent', 'pt', '2026-12-01T10:00:00Z', NULL, ?2)", (id, payload.to_string())).unwrap();
    thread("t", json!({"lineage": {"relationshipToParent": null}}));
    thread("helper", json!({"lineage": {"relationshipToParent": "subagent"}}));
    c.execute("INSERT INTO orchestration_v2_projection_provider_threads VALUES ('pt', ?1)", [json!({"nativeThreadRef": {"nativeId": S1}}).to_string()]).unwrap();
    for id in ["t", "helper"] {
        c.execute("INSERT INTO orchestration_v2_projection_messages VALUES (?1, 'user', '1', ?2)", (id, json!({"text": "Make a site"}).to_string())).unwrap();
    }
    let items = [
        ("user_message", json!({"id": "1", "text": "Make a site"})),
        ("reasoning", json!({"id": "2", "text": "hm"})),
        ("command_execution", json!({"id": "3", "input": "npm i", "output": "ok", "exitCode": 0})),
        ("dynamic_tool", json!({"id": "4", "toolName": "Read", "input": {"file_path": "a.html"}, "output": {"stdout": "hi"}})),
        ("assistant_message", json!({"id": "5", "text": "Made."})),
    ];
    for (i, (kind, d)) in items.iter().enumerate() {
        c.execute("INSERT INTO orchestration_v2_projection_turn_items VALUES (?1, 't', ?2, ?3, ?4)", (i.to_string(), i as i64, kind, d.to_string())).unwrap();
    }
    drop(c);
    let list = t3::list(&r.t3, &r).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!((list[0].project.as_deref(), list[0].ai.as_str()), (Some("/work/site"), "claude"));
    assert!(list[0].session.as_ref().unwrap().file.is_some());
    assert_eq!(keys("t3", &list[0]), ["t3:t".to_string(), format!("claude:{S1}")]);
    assert_eq!(keys("claude", &claude_code::list(&r.claude)[0]), [format!("claude:{S1}")]);
    let events = t3::load(&r.t3, "t").unwrap();
    assert_eq!(told(&events), pairs(&[("user", "Make a site"), ("tool", "npm i"), ("tool_out", "ok"), ("tool", "a.html"), ("tool_out", "hi"), ("text", "Made."), ("done", "")]));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn opencode_sessions_are_read_from_both_layouts() {
    let dir = folder("opencode");
    let c = Connection::open(dir.join("opencode.db")).unwrap();
    c.execute_batch(
        "CREATE TABLE session_v2 (id TEXT, parent_id TEXT, title TEXT, directory TEXT, time_updated INTEGER, revert TEXT);
         CREATE TABLE session_message (id TEXT, session_id TEXT, type TEXT, seq INTEGER, data TEXT);
         CREATE TABLE session (id TEXT, parent_id TEXT, title TEXT, directory TEXT, time_updated INTEGER);
         CREATE TABLE message (id TEXT, session_id TEXT, time_created INTEGER, data TEXT);
         CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, data TEXT);
         INSERT INTO session_v2 VALUES ('new', NULL, 'New session - 1', '/a', 1796119200000, '{\"messageID\":\"s3\"}'), ('child', 'new', 'x', '/a', 1, NULL);
         INSERT INTO session VALUES ('old', NULL, 'Old one', '/b', 1796119100000);",
    )
    .unwrap();
    let put = |kind: &str, seq: i64, d: Value| c.execute("INSERT INTO session_message VALUES ('s' || ?2, 'new', ?1, ?2, ?3)", (kind, seq, d.to_string())).unwrap();
    put("user", 1, json!({"text": "Say hi"}));
    put("assistant", 2, json!({"content": [{"type": "reasoning", "text": "hm"}, {"type": "tool", "id": "k", "name": "bash", "state": {"status": "error", "input": {"command": "hi"}, "error": {"message": "no hi"}}}, {"type": "text", "text": "Hi"}]}));
    put("user", 3, json!({"text": "taken back"}));
    put("assistant", 4, json!({"content": [{"type": "text", "text": "taken back too"}]}));
    c.execute("INSERT INTO message VALUES ('m1', 'old', 1, ?1), ('m2', 'old', 2, ?2)", (json!({"role": "user"}).to_string(), json!({"role": "assistant"}).to_string())).unwrap();
    let part = |id: &str, m: &str, d: Value| c.execute("INSERT INTO part VALUES (?1, ?2, 'old', ?3)", (id, m, d.to_string())).unwrap();
    part("p1", "m1", json!({"type": "text", "text": "Look"}));
    part("p2", "m2", json!({"type": "tool", "tool": "read", "callID": "z", "state": {"status": "completed", "input": {"filePath": "x"}, "output": "body"}}));
    part("p3", "m2", json!({"type": "text", "text": "Seen"}));
    drop(c);
    let list = opencode::list(&dir).unwrap();
    assert_eq!(list.iter().map(|f| (f.id.as_str(), f.name.as_str(), f.updated)).collect::<Vec<_>>(), [("new", "Say hi", 1_796_119_200.0), ("old", "Old one", 1_796_119_100.0)]);
    let new = opencode::load(&dir, "new").unwrap();
    assert_eq!(told(&new), pairs(&[("user", "Say hi"), ("tool", "hi"), ("tool_out", "no hi"), ("text", "Hi"), ("done", "")]));
    assert_eq!(new[2]["error"], true);
    assert_eq!(told(&opencode::load(&dir, "old").unwrap()), pairs(&[("user", "Look"), ("tool", "x"), ("tool_out", "body"), ("text", "Seen"), ("done", "")]));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn gemini_cli_sessions_are_read() {
    let dir = folder("gemini");
    let path = dir.join("tmp/abc/chats/session-2026-12-01T10-00-s.json");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(dir.join("tmp/abc/.project_root"), "/work/g\n").unwrap();
    let chat = json!({"sessionId": "s", "lastUpdated": "2026-12-01T10:00:00Z", "messages": [
        {"id": "1", "type": "user", "content": [{"text": "Hello"}]},
        {"id": "2", "type": "gemini", "content": "Hi.", "toolCalls": [{"id": "k", "name": "read_file", "args": {"path": "a"}, "status": "success", "resultDisplay": "text"}]},
    ]});
    fs::write(&path, chat.to_string()).unwrap();
    let list = gemini_cli::list(&dir);
    assert_eq!((list[0].name.as_str(), list[0].project.as_deref()), ("Hello", Some("/work/g")));
    assert_eq!(told(&gemini_cli::load(&dir, "s").unwrap()), pairs(&[("user", "Hello"), ("text", "Hi."), ("tool", "a"), ("tool_out", "text"), ("done", "")]));
    let _ = fs::remove_dir_all(dir);
}

fn chatgpt_export() -> Value {
    let said = |role: &str, text: &str| json!({"author": {"role": role}, "recipient": "all", "content": {"content_type": "text", "parts": [text]}});
    json!([{"title": "Trip", "conversation_id": "g1", "update_time": 1_796_119_200.5, "current_node": "d", "mapping": {
        "r": {"parent": null, "children": ["a"], "message": null},
        "a": {"parent": "r", "children": ["b", "x"], "message": said("user", "Plan a trip")},
        "x": {"parent": "a", "children": [], "message": said("assistant", "Dropped answer")},
        "b": {"parent": "a", "children": ["c"], "message": said("assistant", "Where to? \u{e200}cite\u{e202}turn0\u{e201}")},
        "c": {"parent": "b", "children": ["d"], "message": said("user", "Oslo")},
        "d": {"parent": "c", "children": [], "message": said("assistant", "Oslo it is.")},
    }}])
}

fn zip_of(path: &Path, name: &str, body: &str) {
    let mut z = zip::ZipWriter::new(fs::File::create(path).unwrap());
    z.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
    z.write_all(body.as_bytes()).unwrap();
    z.finish().unwrap();
}

fn all(path: &Path) -> Vec<Thread> {
    let mut out = Vec::new();
    web_export::each(path, true, &mut |t| {
        out.push(t);
        true
    })
    .unwrap();
    out
}

#[test]
fn a_chatgpt_export_keeps_the_answers_that_were_kept() {
    let dir = folder("chatgpt");
    let path = dir.join("export.zip");
    zip_of(&path, "conversations-000.json", &chatgpt_export().to_string());
    let list = web_export::list(&path).unwrap();
    assert_eq!((list[0].id.as_str(), list[0].name.as_str(), list[0].ai.as_str()), ("g1", "Trip", "chatgpt"));
    assert_eq!(keys("export", &list[0]), ["chatgpt-web:g1"]);
    assert_eq!(told(&all(&path)[0].events), pairs(&[("user", "Plan a trip"), ("text", "Where to?"), ("done", ""), ("user", "Oslo"), ("text", "Oslo it is."), ("done", "")]));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_claude_export_is_read_from_plain_json() {
    let dir = folder("claude-web");
    let path = dir.join("conversations.json");
    let chat = json!([{"uuid": "w", "name": "", "updated_at": "2026-12-01T10:00:00.5Z", "chat_messages": [
        {"uuid": "1", "sender": "human", "text": "Read this", "content": [{"type": "text", "text": "Read this"}], "attachments": [{"file_name": "a.pdf"}], "files": []},
        {"uuid": "2", "sender": "assistant", "text": "", "content": [{"type": "thinking", "thinking": "hm"}, {"type": "text", "text": "It says hi."}]},
    ]}]);
    fs::write(&path, chat.to_string()).unwrap();
    assert_eq!(web_export::list(&path).unwrap()[0].name, "Read this");
    assert_eq!(told(&all(&path)[0].events), pairs(&[("user", "Read this\n\nAttached: a.pdf"), ("text", "It says hi."), ("done", "")]));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_zip_without_chats_says_so() {
    let dir = folder("empty-zip");
    let path = dir.join("x.zip");
    zip_of(&path, "readme.txt", "hi");
    assert!(web_export::list(&path).unwrap_err().contains("no conversations"));
    fs::write(dir.join("y.json"), "nope").unwrap();
    assert!(web_export::list(&dir.join("y.json")).is_err());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn worktrees_belong_to_their_project_and_scratch_folders_to_none() {
    let at = |p: &str| folder_of(Some(p));
    #[cfg(windows)]
    {
        assert_eq!(at("c:\\Work\\game\\.claude\\worktrees\\brave-fox").as_deref(), Some("C:\\Work\\game"));
        assert_eq!(at("C:/Work/game/").as_deref(), Some("C:\\Work\\game"));
        assert_eq!(at("C:\\"), None);
    }
    #[cfg(not(windows))]
    {
        assert_eq!(at("/work/game/.claude/worktrees/brave-fox").as_deref(), Some("/work/game"));
        assert_eq!(at("/"), None);
    }
    assert_eq!(at(&paths::home_dir().display().to_string()), None);
    assert_eq!(at("relative"), None);
    assert_eq!(folder_of(None), None);
}

#[test]
fn an_imported_chat_is_saved_with_what_came_before_and_opens_again() {
    let events = vec![json!({"kind": "user", "text": "Build the door"}), json!({"kind": "text", "text": "Built."}), json!({"kind": "done"})];
    let found = Found { id: "z".into(), name: "Door".into(), origin: "Claude".into(), ai: "claude".into(), updated: 1_796_119_200.0, ..Found::default() };
    let id = store(&found, events, &HashMap::new()).unwrap();
    let saved = ChatDb::shared().read_chat_json(&id).unwrap();
    assert_eq!((saved["name"].as_str(), saved["updated"].as_f64(), saved["session"].as_str()), (Some("Door"), Some(1_796_119_200.0), None));
    let before = saved["handover"].as_str().unwrap();
    assert!(before.contains("User: Build the door") && before.contains("Built."));
    assert!(saved["carry"]["note"].as_str().unwrap().contains("imported into Fridae from Claude"));
    assert!(store(&found, vec![json!({"kind": "text", "text": "alone"})], &HashMap::new()).is_err());
    ChatDb::shared().purge_chat(&id);
}

#[test]
fn a_folder_goes_where_it_was_sent() {
    let dir = folder("place");
    let sent = |to: &str| HashMap::from([(String::new(), to.to_string())]);
    assert_eq!(project_for(None, &sent(NONE)), Ok(None));
    assert_eq!(project_for(None, &HashMap::new()), Ok(None));
    assert!(project_for(None, &sent("/not/a/project")).is_err());
    projects::note(&dir.display().to_string());
    assert_eq!(project_for(None, &sent(&dir.display().to_string())), Ok(Some(dir.display().to_string())));
    projects::forget(&dir.display().to_string());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn going_back_to_the_first_claude_message_leaves_the_first_try_out() {
    let dir = folder("rewind-first");
    let r = roots(&dir);
    lines(
        &r.claude.join("projects/x").join(format!("{S1}.jsonl")),
        &[
            claude_row("user", "b1", None, json!("wrong start")),
            claude_row("assistant", "b2", Some("b1"), json!([{"type": "text", "text": "wrong answer"}])),
            claude_row("user", "b3", None, json!("right start")),
            claude_row("assistant", "b4", Some("lost"), json!([{"type": "text", "text": "right answer"}])),
        ],
    );
    let events = claude_code::load(&claude_code::list(&r.claude)[0]).unwrap();
    assert_eq!(told(&events), pairs(&[("user", "right start"), ("text", "right answer"), ("done", "")]));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_codex_thread_carried_on_in_a_newer_version_keeps_its_start() {
    let dir = folder("codex-mixed");
    let r = roots(&dir);
    let said = |role: &str, text: &str| json!({"type": "response_item", "payload": {"type": "message", "role": role, "content": [{"type": "input_text", "text": text}]}});
    lines(
        &rollout(&r.codex, S1),
        &[
            meta(S1, json!({})),
            json!({"type": "event_msg", "payload": {"type": "user_message", "message": "Old question"}}),
            said("user", "Old question"),
            said("assistant", "Old answer"),
            said("user", "New question"),
            item(json!({"type": "UserMessage", "content": [{"type": "text", "text": "New question"}]})),
            item(json!({"type": "AgentMessage", "content": [{"type": "Text", "text": "New answer"}]})),
            said("assistant", "New answer"),
        ],
    );
    let events = codex::load(&r.codex, &codex::list(&r.codex)[0]).unwrap();
    assert_eq!(told(&events), pairs(&[("user", "Old question"), ("text", "Old answer"), ("done", ""), ("user", "New question"), ("text", "New answer"), ("done", "")]));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn codex_turns_taken_back_are_left_out_and_a_lone_picture_stays() {
    let dir = folder("codex-undo");
    let r = roots(&dir);
    let ask = |text: &str| item(json!({"type": "UserMessage", "content": [{"type": "text", "text": text}]}));
    let answer = |text: &str| item(json!({"type": "AgentMessage", "content": [{"type": "Text", "text": text}]}));
    lines(
        &rollout(&r.codex, S1),
        &[
            meta(S1, json!({})),
            item(json!({"type": "UserMessage", "content": [{"type": "local_image", "path": "a.png"}]})),
            answer("A cat."),
            ask("wrong"),
            answer("wrong too"),
            json!({"type": "event_msg", "payload": {"type": "thread_rolled_back", "num_turns": 1}}),
            ask("right"),
        ],
    );
    let events = codex::load(&r.codex, &codex::list(&r.codex)[0]).unwrap();
    assert_eq!(told(&events), pairs(&[("user", "Picture"), ("text", "A cat."), ("done", ""), ("user", "right"), ("done", "")]));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn the_list_of_imports_is_no_chat_and_hides_what_is_here_already() {
    assert!(!ledger_path().starts_with(paths::work("chats")));
    let session = |id: &str| Some(Session { ai: "claude".into(), id: id.into(), file: None });
    let found = |id: &str, session: Option<Session>| Found { id: id.into(), name: id.into(), session, ..Found::default() };
    let (gone, here) = ("gone-chat".to_string(), "here-chat".to_string());
    let ledger = BTreeMap::from([("t3:thread".to_string(), gone), ("claude:native".to_string(), here.clone())]);
    let open = HashSet::from([here.clone()]);
    assert_eq!(imported_as(&ledger, "t3", &found("thread", session("native")), &open), Some(here));
    assert_eq!(imported_as(&ledger, "t3", &found("other", None), &open), None);
    note_copy("claude", "made-by-fridae", "here-chat");
    let listed = listing("claude", vec![found("made-by-fridae", session("made-by-fridae")), found("theirs", session("theirs"))]).unwrap();
    let ids: Vec<&str> = listed["threads"].as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["theirs"]);
}

#[test]
fn a_chat_that_is_in_an_export_twice_is_imported_once() {
    let dir = folder("twice");
    let path = dir.join("export.zip");
    let mut z = zip::ZipWriter::new(fs::File::create(&path).unwrap());
    for name in ["conversations-000.json", "conversations-001.json"] {
        z.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(chatgpt_export().to_string().replace("g1", "twice-1").replace("Trip", "Twice over").as_bytes()).unwrap();
    }
    z.finish().unwrap();
    run("export", Some(&path), vec!["twice-1".into()], &HashMap::new()).unwrap();
    run("export", Some(&path), vec!["twice-1".into()], &HashMap::new()).unwrap();
    let id = read_ledger().unwrap()["chatgpt-web:twice-1"].clone();
    let named = chats_here().iter().filter(|id| ChatDb::shared().read_chat_json(id).is_some_and(|c| c["name"] == "Twice over")).count();
    assert_eq!(named, 1);
    ChatDb::shared().purge_chat(&id);
    let _ = fs::remove_dir_all(dir);
}
