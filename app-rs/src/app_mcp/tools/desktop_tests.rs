use crate::app_mcp::{self, exposure::Mode, http::shown, keys, tools::testing::serial};
use crate::manager::{self, tests::Rig};
use crate::prelude::*;

const NAME: &str = "private_desktop";

fn run(scope: &keys::Scope, name: &str, args: Value) -> Value {
    app_mcp::call_tool(
        scope,
        name,
        args,
        &AtomicBool::new(false),
        Mode::DeferredProxy,
    )
    .unwrap()
}

fn worker(r: &Rig, ai: &str) -> (Arc<agents::Agent>, keys::Scope) {
    let job = manager::start(
        &r.project,
        manager::Start {
            title: ai.into(),
            message: "Check the editor".into(),
            ai: Some(ai.into()),
            ..Default::default()
        },
    )
    .unwrap();
    let a = agents::get(&job.chat).unwrap();
    a.set_running_for_test(true);
    assert_eq!(a.ai(), ai);
    let scope = keys::global().prepare(&a.id, ai, a.is_subagent()).scope;
    (a, scope)
}

#[test]
fn desktop_tool_rejects_unrelated_chats_and_manager_even_by_name() {
    let _s = serial();
    let r = Rig::new("desktop-access");
    let plain = app_mcp::test_chat("claude");
    for a in [plain.clone(), agents::get(&r.chat).unwrap()] {
        a.set_running_for_test(true);
        let scope = keys::global().prepare(&a.id, &a.ai(), false).scope;
        assert!(!shown(&a.id, Mode::Full).iter().any(|d| d.name == NAME));
        assert!(
            !run(&scope, "tool_search", json!({"query":NAME}))
                .to_string()
                .contains(NAME)
        );
        assert_eq!(
            run(&scope, NAME, json!({"action":"observe"}))["isError"],
            true
        );
    }
    app_mcp::drop_chat(&plain);
}

#[test]
fn desktop_tool_four_providers_in_lite_mode_cannot_open_a_display() {
    let _s = serial();
    for ai in ["claude", "chatgpt", "gemini", "opencode"] {
        let r = Rig::new(&format!("lite-{ai}"));
        let (a, scope) = worker(&r, ai);
        assert!(!shown(&a.id, Mode::Full).iter().any(|d| d.name == NAME));
        assert_eq!(
            run(&scope, NAME, json!({"action":"observe"}))["isError"],
            true
        );
    }
}

#[test]
fn desktop_tool_four_server_workers_have_turn_scoped_access() {
    let _s = serial();
    for ai in ["claude", "chatgpt", "gemini", "opencode"] {
        let r = Rig::new(&format!("server-{ai}"));
        let (a, scope) = worker(&r, ai);
        a.bind_desktop(&scope);
        assert!(shown(&a.id, Mode::Full).iter().any(|d| d.name == NAME));
        assert!(
            run(&scope, "tool_search", json!({"query":NAME}))
                .to_string()
                .contains(NAME)
        );
        assert!(app_mcp::http::list_size_for_test(&a.id) < 10_000);
        let mut stale = scope.clone();
        stale.namespace.push('x');
        for bad in [
            stale,
            keys::Scope {
                ai: crate::bots::AI.into(),
                ..scope.clone()
            },
        ] {
            assert!(run(&bad, NAME, json!({"action":"observe"}))["isError"] == true);
        }
        let lease = a.desktop().unwrap();
        let guard = lease.screen.lock().unwrap();
        assert!(
            run(&scope, NAME, json!({"action":"observe"}))
                .to_string()
                .contains("operation is in progress")
        );
        drop(guard);
        let cancelled = app_mcp::call_tool(
            &scope,
            NAME,
            json!({"action":"observe"}),
            &AtomicBool::new(true),
            Mode::Full,
        )
        .unwrap();
        assert!(cancelled.to_string().contains("cancelled"));
        assert!(
            run(
                &scope,
                NAME,
                json!({"action":"key","key":"Return","view":"other"})
            )
            .to_string()
            .contains("Observe before acting")
        );
        assert!(lease.screen.lock().unwrap().is_none());
        a.stop();
        assert!(a.desktop().is_none());
        assert!(!shown(&a.id, Mode::Full).iter().any(|d| d.name == NAME));
    }
}

#[test]
fn desktop_tool_is_blocked_inside_execute_code_even_for_authorized_workers() {
    let _s = serial();
    let r = Rig::new("desktop-exec-block");
    let (a, scope) = worker(&r, "claude");
    a.bind_desktop(&scope);
    assert!(shown(&a.id, Mode::Full).iter().any(|d| d.name == NAME));
    let script = r#"
import json
avail = [t["name"] for t in tools()]
_, err = try_call("private_desktop", {"action": "observe"})
print(json.dumps({"listed": "private_desktop" in avail, "code": err["code"] if err else None}))
"#;
    let out = run(&scope, "execute_code", json!({"code": script}));
    assert_eq!(out["isError"], false, "{out}");
    let body = &out["structuredContent"];
    assert_eq!(body["ok"], true, "{body}");
    let parsed: Value = serde_json::from_str(body["stdout"].as_str().unwrap().trim()).unwrap();
    assert_eq!(parsed["listed"], false);
    assert_eq!(parsed["code"], "capability_denied");
    a.stop();
}

#[test]
#[ignore = "requires the local private desktop image and Docker on Linux"]
fn desktop_tool_mcp_image_and_input() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let _s = serial();
    let r = Rig::new("desktop-mcp");
    let (a, scope) = worker(&r, "gemini");
    a.bind_desktop(&scope);
    let lease = a.desktop().unwrap();
    *lease.screen.lock().unwrap() =
        Some(crate::cli_bot::desktop::Desktop::launch_for_test().unwrap());
    let proxy = |args| run(&scope, "tool_call", json!({"name":NAME,"arguments":args}));
    let observe = || {
        let frame = proxy(json!({"action":"observe"}));
        assert_eq!(frame["isError"], false, "{}", frame["content"][0]);
        assert_eq!(frame["content"][1]["mimeType"], "image/png");
        assert!(frame["content"][0].to_string().len() < 256);
        let png = STANDARD.decode(frame["content"][1].text("data")).unwrap();
        assert!(png.starts_with(b"\x89PNG"));
        (frame["structuredContent"]["view"].clone(), png)
    };
    let (first, _) = observe();
    let open = json!({"action":"editor","view":first});
    assert_eq!(proxy(open.clone())["isError"], false);
    assert_eq!(proxy(open)["isError"], true);
    sleep(millis(1200));
    let (view, _) = observe();
    let text = "Only this Bot can use this screen";
    assert_eq!(
        proxy(json!({"action":"type","text":text,"view":view}))["isError"],
        false
    );
    sleep(millis(250));
    let (view, png) = observe();
    if let Some(path) = std::env::var_os("FRIDAE_TEST_DESKTOP_PNG") {
        fs::write(path, png).unwrap();
    }
    let rows = json!(a.log_snapshot()).to_string();
    assert!(
        !rows.contains(text) && !rows.contains("iVBOR") && !rows.contains(view.as_str().unwrap())
    );
    keys::global().revoke_chat(&a.id);
    assert_eq!(proxy(json!({"action":"observe"}))["isError"], true);
    drop(lease);
    a.stop();
}
