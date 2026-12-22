//! Project-specific issue trackers. Tokens stay in private application storage.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forgotten_tracker_is_removed() {
        let path = "/sample/tracker/test";
        let file = tracker_file(path, "linear");
        crate::task_queue::write_private_json_700(&file, &Connection::default()).unwrap();
        assert!(file.exists());
        forget(path);
        assert!(!file.exists());
    }
    #[test]
    fn scope_and_host_boundaries() {
        for bad in ["../project", "repo", "a/b/c", "o/%2e", "a/b?x", "a/b#c"] {
            assert!(!scope_ok("github", bad));
        }
        assert!(scope_ok("gitlab", "my-team/subgroup/my.project"));
        assert!(scope_ok("linear", "ENG"));
        assert!(!scope_ok("jira", "T OR 1=1"));
        assert!(jira_host("my-team.atlassian.net"));
        for bad in [
            "user@foo.atlassian.net",
            "a.atlassian.net.evil",
            "a/path.atlassian.net",
            ".atlassian.net",
        ] {
            assert!(!jira_host(bad));
        }
    }

    #[test]
    fn remote_hints_only_accept_expected_hosts() {
        assert_eq!(
            remote_scope("github", "git@github.com:org/repo.git").as_deref(),
            Some("org/repo")
        );
        assert_eq!(
            remote_scope("gitlab", "https://gitlab.com/a/b/c").as_deref(),
            Some("a/b/c")
        );
        assert!(remote_scope("github", "https://github.com.fake/a/b.git").is_none());
    }

    #[test]
    fn private_fields_never_go_to_browser() {
        let settings = Connection {
            token: "private-key".into(),
            email: "hidden".into(),
            scope: "org/repo".into(),
            site: String::new(),
        };
        let view = settings.public().to_string();
        assert!(
            !view.contains("private-key") && !view.contains("hidden") && view.contains("org/repo")
        );
    }
}

mod providers;
use crate::{github, paths, projects};
use crate::store_util::{Fields, err_json};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

#[derive(Serialize, Deserialize, Default)]
struct Connection {
    scope: String,
    token: String,
    email: String,
    site: String,
}
impl Connection {
    fn public(&self) -> Value {
        json!({"scope":self.scope,"site":self.site,"connected":true})
    }
}
fn scope_ok(provider: &str, scope: &str) -> bool {
    if scope.is_empty() || scope.len() > 300 {
        return false;
    }
    match provider {
        "github" | "gitlab" => {
            let n = scope.split('/').count();
            (n == 2 || (provider == "gitlab" && n > 2))
                && scope.split('/').all(|s| {
                    !matches!(s, "" | "." | "..")
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
                })
        }
        "linear" | "jira" => scope
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_'),
        _ => false,
    }
}
fn jira_host(site: &str) -> bool {
    site.strip_suffix(".atlassian.net").is_some_and(|s| {
        !s.is_empty()
            && s.len() <= 63
            && !s.starts_with('-')
            && !s.ends_with('-')
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}
fn remote_scope(provider: &str, url: &str) -> Option<String> {
    let domain = match provider {
        "github" => "github.com",
        "gitlab" => "gitlab.com",
        _ => return None,
    };
    let repo = url
        .strip_prefix(&format!("https://{domain}/"))
        .or_else(|| url.strip_prefix(&format!("git@{domain}:")))?;
    let scope = repo.strip_suffix(".git").unwrap_or(repo);
    scope_ok(provider, scope).then(|| scope.to_string())
}

const TRACKERS: [&str; 4] = ["github", "gitlab", "linear", "jira"];
fn tracker_file(project: &str, provider: &str) -> std::path::PathBuf {
    let hash = paths::hex(&Sha256::digest(project.as_bytes()));
    paths::private_dir()
        .join("issue-trackers")
        .join(format!("{hash}-{provider}.json"))
}
pub(crate) fn forget(project: &str) {
    for provider in TRACKERS {
        let _ = fs::remove_file(tracker_file(project, provider));
    }
}
pub fn handle(body: &Value) -> Value {
    handle_checked(body).unwrap_or_else(|e| err_json(e))
}
fn handle_checked(body: &Value) -> Result<Value, String> {
    let field = |key: &str| body.text(key).trim();
    let project = field("project");
    let provider = field("provider");
    let action = field("action");
    let path = projects::saved_paths()
        .into_iter()
        .find(|p| projects::same(p, project))
        .ok_or("Open a saved project first.")?;
    let project = path.as_str();
    if !TRACKERS.contains(&provider) {
        return Err("Unknown issue tracker.".into());
    }
    let file = tracker_file(project, provider);
    let saved: Option<Connection> = match fs::read(&file) {
        Ok(b) => {
            Some(serde_json::from_slice(&b).map_err(|_| "Could not read tracker configuration.")?)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return Err("Could not open tracker settings.".into()),
    };
    if action == "settings" {
        let hint = if saved.is_none() && matches!(provider, "github" | "gitlab") {
            let (ok, urls) = projects::git_in(Path::new(project), &["remote", "-v"]);
            if ok {
                urls.lines()
                    .filter_map(|l| l.split_whitespace().nth(1))
                    .find_map(|s| remote_scope(provider, s))
            } else {
                None
            }
        } else {
            None
        };
        return Ok(
            json!({"ok":true,"connection":saved.as_ref().map(Connection::public),"hint":hint,"signedIn":provider=="github" && github::connected()}),
        );
    }
    if action == "disconnect" {
        if saved.is_some() {
            fs::remove_file(file).map_err(|_| "Could not disconnect tracker.")?;
        }
        return Ok(json!({"ok":true}));
    }
    let connecting = action == "connect";
    let config = if connecting {
        Connection {
            scope: field("scope").to_string(),
            token: field("token").to_string(),
            email: field("email").to_string(),
            site: field("site").to_ascii_lowercase(),
        }
    } else {
        saved.ok_or("Connect this issue tracker first.")?
    };
    if !scope_ok(provider, &config.scope) {
        return Err("Enter a valid repository or project key.".into());
    }
    if provider == "jira" && (!jira_host(&config.site) || !config.email.contains('@')) {
        return Err("Enter your Jira Cloud host and account email.".into());
    }
    let token = if provider == "github" && config.token.is_empty() {
        github::read_token().ok_or("Sign in to GitHub or enter a token.")?
    } else {
        config.token.clone()
    };
    if token.is_empty() || token.len() > 8192 || token.chars().any(char::is_control) {
        return Err("Enter a valid access token.".into());
    }
    if !matches!(action, "list" | "comment" | "status" | "connect" | "create") {
        return Err("Unknown issue action.".into());
    }
    if (action == "create" && field("title").is_empty())
        || (action == "comment" && field("comment").is_empty())
        || (matches!(action, "comment" | "status") && field("id").is_empty())
    {
        return Err("Missing issue details.".into());
    }
    let check = json!({"action":"list"});
    let mut result = providers::request(
        provider,
        &config.scope,
        &token,
        &config.email,
        &config.site,
        if connecting { &check } else { body },
    )?;
    if action == "status" && !field("state").is_empty() && result["states"].is_array() {
        return Err("That status is unavailable. Refresh the issue and try again.".into());
    }
    if connecting {
        if !projects::known(project) {
            return Err("Project removed.".into());
        }
        crate::task_queue::write_private_json_700(&file, &config)
            .map_err(|_| "Could not save issue tracker settings.")?;
        result["connection"] = config.public();
    }
    result["ok"] = json!(true);
    Ok(result)
}
