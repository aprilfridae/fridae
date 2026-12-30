//! The server Bot policy applies only to Fridae's four CLI providers.
use crate::prelude::*;

pub(crate) fn server() -> bool {
    cfg!(target_os = "linux") && crate::remote_host::headless()
}

/// Called only by native runners. Installed programs and hosted services have their own dispatch.
pub(crate) fn native(chat: &str, kind: &str) -> bool {
    native_on(server(), chat, kind)
}

fn native_on(headless_linux: bool, chat: &str, kind: &str) -> bool {
    headless_linux
        && matches!(kind, "claude" | "chatgpt" | "gemini" | "opencode")
        && owned(chat)
}

fn owned(chat: &str) -> bool {
    // As in cost accounting, follow explicit helper ownership, never just a shared folder.
    let mut id = chat.to_owned();
    for _ in 0..12 {
        if id.is_empty() { break; }
        if crate::manager::is_manager(&id)
            || crate::manager::job_id_for_notes(&id).is_some()
            || crate::bots::home_of(&id).is_some()
            || crate::server_hooks::chat_agent(&id).is_some()
            || crate::routines::bot_run(&id)
        {
            return true;
        }
        let Some(parent) = crate::agents::get(&id).and_then(|a| a.parent()) else { break };
        id = parent;
    }
    false
}

/// Read current evidence without including filenames, command output or private notes in a service error.
/// Even a clean checkout cannot rule out an external action.
pub(crate) fn uncertain(chat: &str, reason: &str) -> String {
    let folder = crate::agents::get(chat).and_then(|a| {
        a.tree()
            .map(|t| t.folder())
            .or_else(|| a.project().map(PathBuf::from))
    });
    let evidence = folder
        .and_then(|dir| {
            if !dir.join(".git").exists() {
                return None;
            }
            let (ok, files) = crate::projects::git_in(
                &dir,
                &[
                    "--no-optional-locks",
                    "status",
                    "--porcelain",
                    "--untracked-files=normal",
                ],
            );
            if !ok {
                return None;
            }
            let (ok, head) = crate::projects::git_in(&dir, &["rev-parse", "--verify", "HEAD"]);
            let rev = if ok && head.trim().bytes().all(|b| b.is_ascii_hexdigit()) {
                format!(" at {}", clamp_chars(head.trim(), 12))
            } else {
                String::new()
            };
            let status = if files.trim().is_empty() {
                "clean"
            } else {
                "has pending changes"
            };
            Some(format!("Checkout{rev} {status}."))
        })
        .unwrap_or_else(|| "No checkout evidence available.".into());
    format!(
        "Delivery uncertain. The request was not repeated. {evidence} Check the job and any external actions before retrying. {reason}"
    )
}

pub(crate) mod progress;
#[cfg(target_os = "linux")]
pub(crate) mod desktop;

#[test]
fn native_delivery_only_for_server_bot_work() {
    let _s = crate::app_mcp::tools::testing::serial();
    let rig = crate::manager::tests::Rig::new("native-scope");
    let job = rig.start("Check", &[]);
    for ai in ["claude", "chatgpt", "gemini", "opencode"] {
        assert!(native_on(true, &rig.chat, ai));
        assert!(native_on(true, &job.chat, ai));
        assert!(!native_on(false, &job.chat, ai));
        assert!(!native_on(true, "standalone-native-test", ai));
    }
    for ai in ["grok", "cursor", "cloud"] {
        assert!(!native_on(true, &rig.chat, ai));
    }
}
