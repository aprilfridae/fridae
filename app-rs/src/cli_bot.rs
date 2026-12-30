//! The server Bot policy applies only to Fridae's four CLI providers.
use crate::prelude::*;

pub(crate) fn server() -> bool {
    cfg!(target_os = "linux") && crate::remote_host::headless()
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

#[cfg(target_os = "linux")]
pub(crate) mod desktop;
