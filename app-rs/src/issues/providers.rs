//! Issue tracker adapters for GitHub, GitLab.com, Linear and Jira Cloud.
//!
//! The module has one entry point, [`request`], which takes the provider credentials
//! selected by the caller and performs a single bounded HTTPS operation. It never
//! follows redirects and never includes credentials in returned errors.

use std::{collections::HashSet, io::Read, sync::LazyLock, time::Duration};

use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use serde_json::{Value, json};

const GITHUB_API: &str = "https://api.github.com";
const GITLAB_API: &str = "https://gitlab.com/api/v4";
const LINEAR_API: &str = "https://api.linear.app/graphql";
const USER_AGENT: &str = "fridae-studios";
const MAX_RESPONSE: usize = 2 * 1024 * 1024;
const MAX_REQUEST_BODY: usize = 256 * 1024;
const MAX_INPUT_TEXT: usize = 64 * 1024;
const MAX_TITLE: usize = 1024;
const MAX_QUERY: usize = 512;
const MAX_ID: usize = 128;

/// Perform an issue tracker action.
///
/// `provider` is one of `github`, `gitlab` (or `gitlab.com`), `linear`, or `jira`.
/// `scope` is `owner/repo`, `namespace/repo`, a Linear team key, or a Jira project key.
/// `site` is the bare `*.atlassian.net` host for Jira and is ignored for the fixed SaaS
/// providers. `body` has `{action, query?, title?, description?, id?, comment?, state?}`.
///
/// List operations and a Jira status operation without `state` return
/// `{issues: [{id, key, title, state, url, description}], states: [{id, name}]}`.
/// Mutations return `{ok: true}`.
pub(super) fn request(
    provider: &str,
    scope: &str,
    token: &str,
    email: &str,
    site: &str,
    body: &Value,
) -> Result<Value, String> {
    request_with_base(provider, scope, token, email, site, body, None)
}

fn request_with_base(
    provider: &str,
    scope: &str,
    token: &str,
    email: &str,
    site: &str,
    body: &Value,
    base_override: Option<&str>,
) -> Result<Value, String> {
    let canonical = match provider.trim().to_ascii_lowercase().as_str() {
        "github" => "github",
        "gitlab" | "gitlab.com" => "gitlab",
        "linear" => "linear",
        "jira" | "jira-cloud" | "jira cloud" => "jira",
        _ => return Err("Unsupported issue tracker provider.".into()),
    };
    let action = body
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if !matches!(action.as_str(), "list" | "create" | "comment" | "status") {
        return Err("Unsupported issue tracker action.".into());
    }
    match canonical {
        "github" => {
            let token = checked_token("GitHub", token)?;
            github_request(scope, token, &action, body, base_override)
        }
        "gitlab" => {
            let token = checked_token("GitLab", token)?;
            gitlab_request(scope, token, &action, body, base_override)
        }
        "linear" => {
            let token = checked_token("Linear", token)?;
            linear_request(scope, token, &action, body, base_override)
        }
        "jira" => {
            let token = checked_token("Jira", token)?;
            jira_request(scope, token, email, site, &action, body, base_override)
        }
        _ => Err("Unsupported issue tracker provider.".into()),
    }
}

// ----------------------------------------------------------------------------- common helpers

fn http_agent() -> ureq::Agent {
    use ureq::tls::{TlsConfig, TlsProvider};
    static AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .http_status_as_error(false)
            .max_redirects(0)
            .proxy(None)
            .tls_config(
                TlsConfig::builder()
                    .provider(TlsProvider::NativeTls)
                    .build(),
            )
            .build()
            .into()
    });
    AGENT.clone()
}

/// RFC 3986 percent-encoding for path segments and query values.
fn enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn checked_token<'a>(who: &str, token: &'a str) -> Result<&'a str, String> {
    let token = token.trim();
    if token.is_empty() {
        return Err(format!("{who} token is missing."));
    }
    if token.len() > 8192 || token.chars().any(|c| c.is_control()) {
        return Err(format!("{who} token is invalid."));
    }
    Ok(token)
}

fn bearer(token: &str) -> String {
    let token = token.trim();
    if token
        .get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case("bearer "))
    {
        token.to_string()
    } else {
        format!("Bearer {token}")
    }
}

fn secret_list(parts: &[&str]) -> Vec<String> {
    parts
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| s.len() >= 3)
        .collect()
}

fn redact(text: &str, secrets: &[String]) -> String {
    let mut text = text.to_string();
    for secret in secrets {
        if !secret.is_empty() {
            text = text.replace(secret.as_str(), "[redacted]");
        }
    }
    let cleaned: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let collapsed = cleaned
        .split_whitespace()
        .map(|word| {
            if word.contains('@') {
                "[redacted]"
            } else {
                word
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    if collapsed.chars().count() > 240 {
        let mut short: String = collapsed.chars().take(240).collect();
        short.push_str("...");
        short
    } else {
        collapsed
    }
}

struct Reply {
    status: u16,
    json: Value,
}

fn send(
    who: &str,
    method: &str,
    url: &str,
    headers: &[(&str, String)],
    payload: Option<&Value>,
) -> Result<Reply, String> {
    let agent = http_agent();
    let result = if method == "GET" {
        let mut req = agent.get(url);
        for (name, value) in headers {
            req = req.header(*name, value.as_str());
        }
        req.call()
    } else {
        let mut req = match method {
            "POST" => agent.post(url),
            "PATCH" => agent.patch(url),
            "PUT" => agent.put(url),
            _ => return Err("Unsupported request method.".into()),
        };
        for (name, value) in headers {
            req = req.header(*name, value.as_str());
        }
        let bytes = serde_json::to_vec(payload.ok_or("Missing request body.")?)
            .map_err(|_| "Could not prepare the request.")?;
        if bytes.len() > MAX_REQUEST_BODY {
            return Err("The request is too large.".into());
        }
        req.header("Content-Type", "application/json")
            .send(bytes.as_slice())
    };
    let mut resp = result.map_err(|_| format!("Could not reach {who}."))?;
    let status = resp.status().as_u16();
    let mut buf = Vec::new();
    resp.body_mut()
        .as_reader()
        .take((MAX_RESPONSE as u64) + 1)
        .read_to_end(&mut buf)
        .map_err(|_| format!("Could not read the reply from {who}."))?;
    if buf.len() > MAX_RESPONSE {
        return Err(format!("The reply from {who} is too large."));
    }
    let json = if buf.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&buf).unwrap_or(Value::Null)
    };
    Ok(Reply { status, json })
}

fn collect_strings(value: &Value, out: &mut Vec<String>, depth: usize) {
    if depth > 4 || out.len() >= 4 {
        return;
    }
    match value {
        Value::String(s) => {
            if !s.trim().is_empty() {
                out.push(s.clone());
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_strings(item, out, depth + 1);
                if out.len() >= 4 {
                    break;
                }
            }
        }
        Value::Object(map) => {
            for item in map.values() {
                collect_strings(item, out, depth + 1);
                if out.len() >= 4 {
                    break;
                }
            }
        }
        _ => {}
    }
}

fn provider_message(provider: &str, value: &Value) -> String {
    let mut parts = Vec::new();
    match provider {
        "Linear" => {
            if let Some(errors) = value.get("errors").and_then(Value::as_array) {
                for err in errors {
                    if let Some(msg) = err.get("message").and_then(Value::as_str) {
                        parts.push(msg.to_string());
                    }
                }
            }
        }
        "Jira" => {
            collect_strings(&value["errorMessages"], &mut parts, 0);
            collect_strings(&value["errors"], &mut parts, 0);
            if parts.is_empty() {
                collect_strings(&value["error"], &mut parts, 0);
            }
        }
        _ => {
            for key in ["message", "error_description", "error", "errors"] {
                collect_strings(&value[key], &mut parts, 0);
                if !parts.is_empty() {
                    break;
                }
            }
        }
    }
    parts.join("; ")
}

fn expect_ok(provider: &str, reply: Reply, secrets: &[String]) -> Result<Value, String> {
    if (300..400).contains(&reply.status) {
        return Err(format!(
            "{provider} returned a redirect, which is not allowed."
        ));
    }
    if (200..300).contains(&reply.status) {
        return Ok(reply.json);
    }
    let detail = redact(&provider_message(provider, &reply.json), secrets);
    if detail.is_empty() {
        Err(format!(
            "{provider} request failed (HTTP {}).",
            reply.status
        ))
    } else {
        Err(redact(
            &format!(
                "{provider} request failed (HTTP {}): {detail}",
                reply.status
            ),
            secrets,
        ))
    }
}

fn status_of(
    provider: &str,
    reply: Result<Reply, String>,
    secrets: &[String],
) -> Result<Value, String> {
    expect_ok(provider, reply?, secrets)
}

fn ok_value() -> Value {
    json!({"ok": true})
}

fn list_value(issues: Vec<Value>, states: Vec<Value>) -> Value {
    json!({"issues": issues, "states": states})
}

fn states_value(states: Vec<Value>) -> Value {
    json!({"issues": [], "states": states})
}

fn id_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn str_or(value: &Value, key: &str, fallback: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or(fallback)
        .to_string()
}

fn make_issue(
    id: &str,
    key: &str,
    title: &str,
    state: &str,
    url: &str,
    description: &str,
) -> Value {
    json!({
        "id": id,
        "key": key,
        "title": title,
        "state": state,
        "url": url,
        "description": description,
    })
}

fn make_state(id: &str, name: &str) -> Value {
    json!({"id": id, "name": name})
}

fn checked_text(body: &Value, key: &str) -> Result<Option<String>, String> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            if s.len() > MAX_INPUT_TEXT {
                Err("Text field is too long.".into())
            } else {
                Ok(Some(s.clone()))
            }
        }
        _ => Err("Invalid text field.".into()),
    }
}

fn required_text(body: &Value, key: &str, missing: &str, max: usize) -> Result<String, String> {
    let value = checked_text(body, key)?.unwrap_or_default();
    if value.trim().is_empty() {
        return Err(missing.into());
    }
    if value.len() > max {
        return Err("Text field is too long.".into());
    }
    Ok(value)
}

fn query_text(body: &Value) -> Result<Option<String>, String> {
    match body.get("query") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() {
                Ok(None)
            } else if t.len() > MAX_QUERY {
                Err("Search query is too long.".into())
            } else {
                Ok(Some(t.to_string()))
            }
        }
        _ => Err("Invalid search query.".into()),
    }
}

fn state_text(body: &Value) -> Result<Option<String>, String> {
    match body.get("state") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() {
                Ok(None)
            } else if t.len() > 256 {
                Err("State name is too long.".into())
            } else {
                Ok(Some(t.to_string()))
            }
        }
        _ => Err("Invalid state.".into()),
    }
}

fn id_text(body: &Value) -> Result<String, String> {
    let value = match body.get("id") {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => return Err("Issue id is required.".into()),
    };
    if value.is_empty() || value.len() > MAX_ID {
        return Err("Invalid issue id.".into());
    }
    Ok(value)
}

fn validate_segment(segment: &str) -> Result<(), String> {
    if segment.is_empty()
        || segment.len() > 100
        || segment == "."
        || segment == ".."
        || !segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err("Invalid repository scope.".into());
    }
    Ok(())
}

fn split_scope(scope: &str, min: usize, max: usize) -> Result<Vec<String>, String> {
    let raw = scope.trim();
    if raw.is_empty() || raw.len() > 256 {
        return Err("Invalid repository scope.".into());
    }
    let parts: Vec<&str> = raw.split('/').collect();
    if parts.len() < min || parts.len() > max {
        return Err("Invalid repository scope.".into());
    }
    for part in &parts {
        validate_segment(part)?;
    }
    Ok(parts.into_iter().map(str::to_string).collect())
}

fn strip_number_id(id: &str) -> Result<String, String> {
    let raw = id.trim().trim_start_matches('#');
    if raw.is_empty() || raw.len() > 20 || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err("Invalid issue id.".into());
    }
    let n: u64 = raw.parse().map_err(|_| "Invalid issue id.".to_string())?;
    if n == 0 {
        return Err("Invalid issue id.".into());
    }
    Ok(n.to_string())
}

// ----------------------------------------------------------------------------- GitHub

fn github_states() -> Vec<Value> {
    vec![make_state("open", "Open"), make_state("closed", "Closed")]
}

fn github_request(
    scope: &str,
    token: &str,
    action: &str,
    body: &Value,
    base_override: Option<&str>,
) -> Result<Value, String> {
    let who = "GitHub";
    let base = base_override.unwrap_or(GITHUB_API).trim_end_matches('/');
    let parts = split_scope(scope, 2, 2)?;
    let owner = parts[0].as_str();
    let repo = parts[1].as_str();
    let repo_path = format!("{}/{}", enc(owner), enc(repo));
    let secrets = secret_list(&[token, &bearer(token)]);
    let headers = vec![
        ("Accept", "application/vnd.github+json".to_string()),
        ("Authorization", bearer(token)),
        ("X-GitHub-Api-Version", "2022-11-28".to_string()),
        ("User-Agent", USER_AGENT.to_string()),
    ];

    match action {
        "list" => {
            let query = query_text(body)?;
            let url = if let Some(q) = query {
                let search = format!("repo:{owner}/{repo} is:issue {q}");
                format!("{base}/search/issues?q={}&per_page=50", enc(&search))
            } else {
                format!("{base}/repos/{repo_path}/issues?state=all&per_page=50")
            };
            let value = status_of(who, send(who, "GET", &url, &headers, None), &secrets)?;
            let items: &[Value] = if let Some(arr) = value.as_array() {
                arr.as_slice()
            } else if let Some(arr) = value.get("items").and_then(Value::as_array) {
                arr.as_slice()
            } else {
                &[]
            };
            let mut issues = Vec::new();
            for item in items {
                if item.get("pull_request").is_some()
                    || item["repository_url"].as_str().is_some_and(|u| {
                        !u.eq_ignore_ascii_case(&format!("{base}/repos/{repo_path}"))
                    })
                {
                    continue;
                }
                let Some(number) = item.get("number").and_then(Value::as_u64) else {
                    continue;
                };
                let id = number.to_string();
                let key = format!("#{number}");
                let title = str_or(item, "title", "");
                let state = str_or(item, "state", "open").to_ascii_lowercase();
                let url = str_or(item, "html_url", "");
                let description = str_or(item, "body", "");
                issues.push(make_issue(&id, &key, &title, &state, &url, &description));
            }
            Ok(list_value(issues, github_states()))
        }
        "create" => {
            let title = required_text(body, "title", "Title is required.", MAX_TITLE)?;
            let description = checked_text(body, "description")?;
            let mut payload = json!({"title": title});
            if let Some(description) = description {
                payload["body"] = Value::String(description);
            }
            let url = format!("{base}/repos/{repo_path}/issues");
            status_of(
                who,
                send(who, "POST", &url, &headers, Some(&payload)),
                &secrets,
            )?;
            Ok(ok_value())
        }
        "comment" => {
            let id = strip_number_id(&id_text(body)?)?;
            let comment = required_text(body, "comment", "Comment is required.", MAX_INPUT_TEXT)?;
            let url = format!("{base}/repos/{repo_path}/issues/{id}/comments");
            let payload = json!({"body": comment});
            status_of(
                who,
                send(who, "POST", &url, &headers, Some(&payload)),
                &secrets,
            )?;
            Ok(ok_value())
        }
        "status" => {
            let id = strip_number_id(&id_text(body)?)?;
            let Some(state) = state_text(body)? else {
                return Ok(states_value(github_states()));
            };
            let mapped = match state.to_ascii_lowercase().as_str() {
                "open" | "opened" | "reopen" => "open",
                "closed" | "close" => "closed",
                _ => return Err("Unknown GitHub issue state.".into()),
            };
            let url = format!("{base}/repos/{repo_path}/issues/{id}");
            let payload = json!({"state": mapped});
            status_of(
                who,
                send(who, "PATCH", &url, &headers, Some(&payload)),
                &secrets,
            )?;
            Ok(ok_value())
        }
        _ => Err("Unsupported issue tracker action.".into()),
    }
}

// ----------------------------------------------------------------------------- GitLab.com

fn gitlab_states() -> Vec<Value> {
    vec![
        make_state("opened", "Opened"),
        make_state("closed", "Closed"),
    ]
}

fn gitlab_request(
    scope: &str,
    token: &str,
    action: &str,
    body: &Value,
    base_override: Option<&str>,
) -> Result<Value, String> {
    let who = "GitLab";
    let base = base_override.unwrap_or(GITLAB_API).trim_end_matches('/');
    let parts = split_scope(scope, 2, 20)?;
    let project = enc(&parts.join("/"));
    let secrets = secret_list(&[token]);
    let headers = vec![
        ("Accept", "application/json".to_string()),
        ("PRIVATE-TOKEN", token.to_string()),
        ("User-Agent", USER_AGENT.to_string()),
    ];

    match action {
        "list" => {
            let query = query_text(body)?;
            let mut url = format!(
                "{base}/projects/{project}/issues?per_page=50&order_by=updated_at&sort=desc"
            );
            if let Some(q) = query {
                url.push_str("&search=");
                url.push_str(&enc(&q));
            }
            let value = status_of(who, send(who, "GET", &url, &headers, None), &secrets)?;
            let mut issues = Vec::new();
            if let Some(items) = value.as_array() {
                for item in items {
                    let iid = match item.get("iid") {
                        Some(v) if !id_string(v).is_empty() => id_string(v),
                        _ => continue,
                    };
                    let key = format!("#{iid}");
                    let title = str_or(item, "title", "");
                    let state = str_or(item, "state", "opened").to_ascii_lowercase();
                    let url = str_or(item, "web_url", "");
                    let description = str_or(item, "description", "");
                    issues.push(make_issue(&iid, &key, &title, &state, &url, &description));
                }
            }
            Ok(list_value(issues, gitlab_states()))
        }
        "create" => {
            let title = required_text(body, "title", "Title is required.", MAX_TITLE)?;
            let description = checked_text(body, "description")?;
            let mut payload = json!({"title": title});
            if let Some(description) = description {
                payload["description"] = Value::String(description);
            }
            let url = format!("{base}/projects/{project}/issues");
            status_of(
                who,
                send(who, "POST", &url, &headers, Some(&payload)),
                &secrets,
            )?;
            Ok(ok_value())
        }
        "comment" => {
            let id = strip_number_id(&id_text(body)?)?;
            let comment = required_text(body, "comment", "Comment is required.", MAX_INPUT_TEXT)?;
            let url = format!("{base}/projects/{project}/issues/{id}/notes");
            let payload = json!({"body": comment});
            status_of(
                who,
                send(who, "POST", &url, &headers, Some(&payload)),
                &secrets,
            )?;
            Ok(ok_value())
        }
        "status" => {
            let id = strip_number_id(&id_text(body)?)?;
            let Some(state) = state_text(body)? else {
                return Ok(states_value(gitlab_states()));
            };
            let event = match state.to_ascii_lowercase().as_str() {
                "opened" | "open" | "reopen" | "reopened" => "reopen",
                "closed" | "close" => "close",
                _ => return Err("Unknown GitLab issue state.".into()),
            };
            let url = format!("{base}/projects/{project}/issues/{id}");
            let payload = json!({"state_event": event});
            status_of(
                who,
                send(who, "PUT", &url, &headers, Some(&payload)),
                &secrets,
            )?;
            Ok(ok_value())
        }
        _ => Err("Unsupported issue tracker action.".into()),
    }
}

// ----------------------------------------------------------------------------- Linear

const LINEAR_TEAM_QUERY: &str = r#"
query TeamInfo($team: String!) {
  teams(first: 1, filter: {key: {eq: $team}}) {
    nodes { id states(first: 100) { nodes { id name } } }
  }
}
"#;

const LINEAR_LIST_QUERY: &str = r#"
query TeamIssues($team: String!, $first: Int!, $filter: IssueFilter) {
  issues(first: $first, filter: $filter) {
    nodes { id identifier title state { id name } url description }
  }
  teams(first: 1, filter: {key: {eq: $team}}) {
    nodes { id states(first: 100) { nodes { id name } } }
  }
}
"#;

const LINEAR_ISSUE_STATES_QUERY: &str = r#"
query IssueAndStates($issue: String!, $team: String!) {
  issue(id: $issue) { id }
  teams(first: 1, filter: {key: {eq: $team}}) {
    nodes { id states(first: 100) { nodes { id name } } }
  }
}
"#;

const LINEAR_ISSUE_ID_QUERY: &str = r#"
query IssueId($issue: String!) {
  issue(id: $issue) { id }
}
"#;

const LINEAR_CREATE_QUERY: &str = r#"
mutation CreateIssue($input: IssueCreateInput!) {
  issueCreate(input: $input) {
    success
    issue { id identifier title state { id name } url description }
  }
}
"#;

const LINEAR_COMMENT_MUTATION: &str = r#"
mutation AddComment($input: CommentCreateInput!) {
  commentCreate(input: $input) { success }
}
"#;

const LINEAR_UPDATE_MUTATION: &str = r#"
mutation UpdateIssue($id: String!, $input: IssueUpdateInput!) {
  issueUpdate(id: $id, input: $input) { success }
}
"#;

fn linear_scope(scope: &str) -> Result<String, String> {
    let key = scope.trim();
    if key.is_empty()
        || key.len() > 64
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err("Invalid Linear team key.".into());
    }
    Ok(key.to_string())
}

fn linear_issue_id(body: &Value) -> Result<String, String> {
    let id = id_text(body)?;
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err("Invalid issue id.".into());
    }
    Ok(id)
}

fn looks_like_uuid(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

fn linear_auth(token: &str) -> String {
    token.trim().to_string()
}

fn linear_graphql(
    endpoint: &str,
    token: &str,
    query: &str,
    variables: Value,
    secrets: &[String],
) -> Result<Value, String> {
    let headers = vec![
        ("Accept", "application/json".to_string()),
        ("Authorization", linear_auth(token)),
        ("User-Agent", USER_AGENT.to_string()),
    ];
    let payload = json!({"query": query, "variables": variables});
    let value = status_of(
        "Linear",
        send("Linear", "POST", endpoint, &headers, Some(&payload)),
        secrets,
    )?;
    if let Some(errors) = value.get("errors").and_then(Value::as_array) {
        if !errors.is_empty() {
            let mut parts = Vec::new();
            for err in errors {
                if let Some(msg) = err.get("message").and_then(Value::as_str) {
                    parts.push(msg.to_string());
                }
            }
            let detail = redact(&parts.join("; "), secrets);
            return Err(if detail.is_empty() {
                "Linear returned an error.".to_string()
            } else {
                format!("Linear returned an error: {detail}")
            });
        }
    }
    Ok(value)
}

fn linear_state_list(team: &Value) -> Vec<Value> {
    let mut states = Vec::new();
    if let Some(nodes) = team
        .get("states")
        .and_then(|s| s.get("nodes"))
        .and_then(Value::as_array)
    {
        for node in nodes {
            let id = id_string(&node["id"]);
            let name = str_or(node, "name", "");
            if id.is_empty() && name.is_empty() {
                continue;
            }
            states.push(make_state(&id, &name));
        }
    }
    states
}

fn linear_team_info(
    endpoint: &str,
    token: &str,
    team_key: &str,
    secrets: &[String],
) -> Result<(String, Vec<Value>), String> {
    let value = linear_graphql(
        endpoint,
        token,
        LINEAR_TEAM_QUERY,
        json!({"team": team_key}),
        secrets,
    )?;
    let team = &value["data"]["teams"]["nodes"][0];
    if !team.is_object() {
        return Err("Linear team was not found.".into());
    }
    let team_id = id_string(&team["id"]);
    if team_id.is_empty() {
        return Err("Linear team was not found.".into());
    }
    Ok((team_id, linear_state_list(team)))
}

fn linear_resolve_issue(
    endpoint: &str,
    token: &str,
    id: &str,
    secrets: &[String],
) -> Result<String, String> {
    if looks_like_uuid(id) {
        return Ok(id.to_string());
    }
    let value = linear_graphql(
        endpoint,
        token,
        LINEAR_ISSUE_ID_QUERY,
        json!({"issue": id}),
        secrets,
    )?;
    let issue_id = id_string(&value["data"]["issue"]["id"]);
    if issue_id.is_empty() {
        return Err("Linear issue was not found.".into());
    }
    Ok(issue_id)
}

fn linear_request(
    scope: &str,
    token: &str,
    action: &str,
    body: &Value,
    base_override: Option<&str>,
) -> Result<Value, String> {
    let endpoint = base_override.unwrap_or(LINEAR_API);
    let team_key = linear_scope(scope)?;
    let secrets = secret_list(&[token, &linear_auth(token)]);

    match action {
        "list" => {
            let query = query_text(body)?;
            let mut filter = json!({"team": {"key": {"eq": team_key}}});
            if let Some(q) = query {
                filter["or"] = json!([
                    {"title": {"containsIgnoreCase": q}},
                    {"description": {"containsIgnoreCase": q}}
                ]);
            }
            let value = linear_graphql(
                endpoint,
                token,
                LINEAR_LIST_QUERY,
                json!({"team": team_key, "first": 50, "filter": filter}),
                &secrets,
            )?;
            let mut issues = Vec::new();
            if let Some(nodes) = value["data"]["issues"]["nodes"].as_array() {
                for node in nodes {
                    let id = id_string(&node["id"]);
                    let identifier = str_or(node, "identifier", "");
                    let key = if identifier.is_empty() {
                        id.clone()
                    } else {
                        identifier
                    };
                    let title = str_or(node, "title", "");
                    let state_name = node["state"]["name"]
                        .as_str()
                        .map(str::to_string)
                        .or_else(|| {
                            let id = id_string(&node["state"]["id"]);
                            (!id.is_empty()).then_some(id)
                        })
                        .unwrap_or_default();
                    let url = str_or(node, "url", "");
                    let description = str_or(node, "description", "");
                    issues.push(make_issue(
                        &id,
                        &key,
                        &title,
                        &state_name,
                        &url,
                        &description,
                    ));
                }
            }
            if !value["data"]["teams"]["nodes"][0].is_object() {
                return Err("Linear team was not found.".into());
            }
            let mut states = linear_state_list(&value["data"]["teams"]["nodes"][0]);
            if states.is_empty() {
                let mut seen = HashSet::new();
                for issue in &issues {
                    let name = issue["state"].as_str().unwrap_or("");
                    if !name.is_empty() && seen.insert(name.to_string()) {
                        states.push(make_state(name, name));
                    }
                }
            }
            Ok(list_value(issues, states))
        }
        "create" => {
            let title = required_text(body, "title", "Title is required.", MAX_TITLE)?;
            let description = checked_text(body, "description")?;
            let (team_id, _) = linear_team_info(endpoint, token, &team_key, &secrets)?;
            let mut input = json!({"teamId": team_id, "title": title});
            if let Some(description) = description {
                input["description"] = Value::String(description);
            }
            let value = linear_graphql(
                endpoint,
                token,
                LINEAR_CREATE_QUERY,
                json!({"input": input}),
                &secrets,
            )?;
            if value["data"]["issueCreate"]["success"].as_bool() != Some(true) {
                return Err("Linear did not create the issue.".into());
            }
            Ok(ok_value())
        }
        "comment" => {
            let id = linear_issue_id(body)?;
            let comment = required_text(body, "comment", "Comment is required.", MAX_INPUT_TEXT)?;
            let issue_id = linear_resolve_issue(endpoint, token, &id, &secrets)?;
            let value = linear_graphql(
                endpoint,
                token,
                LINEAR_COMMENT_MUTATION,
                json!({"input": {"issueId": issue_id, "body": comment}}),
                &secrets,
            )?;
            if value["data"]["commentCreate"]["success"].as_bool() != Some(true) {
                return Err("Linear did not add the comment.".into());
            }
            Ok(ok_value())
        }
        "status" => {
            let Some(want) = state_text(body)? else {
                let (_, states) = linear_team_info(endpoint, token, &team_key, &secrets)?;
                return Ok(states_value(states));
            };
            let id = linear_issue_id(body)?;
            let value = linear_graphql(
                endpoint,
                token,
                LINEAR_ISSUE_STATES_QUERY,
                json!({"issue": id, "team": team_key}),
                &secrets,
            )?;
            let issue_id = id_string(&value["data"]["issue"]["id"]);
            if issue_id.is_empty() {
                return Err("Linear issue was not found.".into());
            }
            let states = linear_state_list(&value["data"]["teams"]["nodes"][0]);
            let wanted_lower = want.to_ascii_lowercase();
            let found = states.iter().find(|state| {
                let sid = state["id"].as_str().unwrap_or("");
                let name = state["name"].as_str().unwrap_or("");
                sid == want || name.eq_ignore_ascii_case(&wanted_lower)
            });
            let Some(state) = found else {
                return Ok(states_value(states));
            };
            let state_id = state["id"].as_str().unwrap_or("").to_string();
            if state_id.is_empty() {
                return Err("Linear state is invalid.".into());
            }
            let value = linear_graphql(
                endpoint,
                token,
                LINEAR_UPDATE_MUTATION,
                json!({"id": issue_id, "input": {"stateId": state_id}}),
                &secrets,
            )?;
            if value["data"]["issueUpdate"]["success"].as_bool() != Some(true) {
                return Err("Linear did not update the issue.".into());
            }
            Ok(ok_value())
        }
        _ => Err("Unsupported issue tracker action.".into()),
    }
}

// ----------------------------------------------------------------------------- Jira Cloud

struct JiraTransition {
    id: String,
    name: String,
    to_name: String,
}

fn jira_host(site: &str) -> Result<String, String> {
    let host = site.trim().to_ascii_lowercase();
    if host.is_empty() || host.len() > 253 {
        return Err("Invalid Jira site. Use a *.atlassian.net host.".into());
    }
    let Some(label) = host.strip_suffix(".atlassian.net") else {
        return Err("Invalid Jira site. Use a *.atlassian.net host.".into());
    };
    if label.is_empty()
        || label.len() > 63
        || label.contains('.')
        || label.starts_with('-')
        || label.ends_with('-')
        || !label
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err("Invalid Jira site. Use a *.atlassian.net host.".into());
    }
    Ok(host)
}

fn jira_key(value: &str, label: &str) -> Result<String, String> {
    let key = value.trim();
    if key.is_empty()
        || key.len() > 64
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(format!("Invalid {label}."));
    }
    Ok(key.to_string())
}

fn jira_auth(token: &str, email: &str) -> Result<(String, Vec<String>), String> {
    let email = email.trim();
    if email.is_empty() || email.len() > 320 || email.chars().any(|c| c.is_control()) {
        return Err("Jira email is required.".into());
    }
    let basic = B64.encode(format!("{email}:{token}"));
    let auth = format!("Basic {basic}");
    let secrets = secret_list(&[token, email, &basic, &auth]);
    Ok((auth, secrets))
}

fn jira_send(
    method: &str,
    url: &str,
    headers: &[(&str, String)],
    payload: Option<&Value>,
    secrets: &[String],
) -> Result<Value, String> {
    status_of("Jira", send("Jira", method, url, headers, payload), secrets)
}

fn adf_document(text: &str) -> Value {
    let mut content = Vec::new();
    for line in text.split('\n') {
        if line.is_empty() {
            content.push(json!({"type": "paragraph", "content": []}));
        } else {
            content.push(json!({
                "type": "paragraph",
                "content": [{"type": "text", "text": line}]
            }));
        }
    }
    json!({"type": "doc", "version": 1, "content": content})
}

fn adf_walk(value: &Value, out: &mut String) {
    match value {
        Value::String(s) => out.push_str(s),
        Value::Array(items) => {
            for item in items {
                adf_walk(item, out);
            }
        }
        Value::Object(map) => {
            let ty = map.get("type").and_then(Value::as_str).unwrap_or("");
            if ty == "text" {
                if let Some(text) = map.get("text").and_then(Value::as_str) {
                    out.push_str(text);
                }
                return;
            }
            if ty == "hardBreak" {
                out.push('\n');
                return;
            }
            if let Some(content) = map.get("content") {
                adf_walk(content, out);
            }
            if matches!(
                ty,
                "paragraph" | "heading" | "listItem" | "codeBlock" | "blockquote" | "rule"
            ) && !out.ends_with('\n')
            {
                out.push('\n');
            }
        }
        _ => {}
    }
}

fn adf_to_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.trim_end().to_string(),
        Value::Null => String::new(),
        _ => {
            let mut out = String::new();
            adf_walk(value, &mut out);
            out.trim_end().to_string()
        }
    }
}

fn jql_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn jira_status_listing(value: &Value) -> Vec<Value> {
    let mut states = Vec::new();
    let mut seen = HashSet::new();
    let Some(issue_types) = value.as_array() else {
        return states;
    };
    let mut push_state = |status: &Value| {
        let id = id_string(&status["id"]);
        let name = str_or(status, "name", "");
        if id.is_empty() && name.is_empty() {
            return;
        }
        let dedupe = if id.is_empty() {
            format!("name:{name}")
        } else {
            format!("id:{id}")
        };
        if seen.insert(dedupe) {
            states.push(make_state(&id, &name));
        }
    };
    for issue_type in issue_types {
        if let Some(statuses) = issue_type.get("statuses").and_then(Value::as_array) {
            for status in statuses {
                push_state(status);
            }
        } else if issue_type.get("id").is_some() || issue_type.get("name").is_some() {
            push_state(issue_type);
        }
    }
    states
}

fn jira_fetch_statuses(
    base: &str,
    headers: &[(&str, String)],
    project_key: &str,
    secrets: &[String],
) -> Result<Vec<Value>, String> {
    let url = format!("{base}/rest/api/3/project/{}/statuses", enc(project_key));
    let value = jira_send("GET", &url, headers, None, secrets)?;
    Ok(jira_status_listing(&value))
}

fn jira_fetch_transitions(
    base: &str,
    headers: &[(&str, String)],
    issue_id: &str,
    secrets: &[String],
) -> Result<Vec<JiraTransition>, String> {
    let url = format!("{base}/rest/api/3/issue/{}/transitions", enc(issue_id));
    let value = jira_send("GET", &url, headers, None, secrets)?;
    let mut out = Vec::new();
    if let Some(items) = value["transitions"].as_array() {
        for item in items {
            let id = id_string(&item["id"]);
            if id.is_empty() {
                continue;
            }
            let to_name = str_or(&item["to"], "name", "");
            let name = item["name"]
                .as_str()
                .map(str::to_string)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| to_name.clone());
            out.push(JiraTransition { id, name, to_name });
        }
    }
    Ok(out)
}

fn jira_request(
    scope: &str,
    token: &str,
    email: &str,
    site: &str,
    action: &str,
    body: &Value,
    base_override: Option<&str>,
) -> Result<Value, String> {
    let host = jira_host(site)?;
    let base = base_override
        .map(|b| b.trim_end_matches('/').to_string())
        .unwrap_or_else(|| format!("https://{host}"));
    let (auth, secrets) = jira_auth(token, email)?;
    let headers = vec![
        ("Accept", "application/json".to_string()),
        ("Authorization", auth),
        ("User-Agent", USER_AGENT.to_string()),
    ];

    match action {
        "list" => {
            let project_key = jira_key(scope, "Jira project key")?;
            let query = query_text(body)?;
            let mut jql = format!("project = \"{project_key}\"");
            if let Some(q) = query {
                let escaped = jql_escape(&q);
                jql.push_str(&format!(
                    " AND (summary ~ \"{escaped}\" OR description ~ \"{escaped}\")"
                ));
            }
            jql.push_str(" ORDER BY updated DESC");
            let url = format!(
                "{base}/rest/api/3/search/jql?jql={}&fields=summary,status,description&maxResults=50",
                enc(&jql)
            );
            let value = jira_send("GET", &url, &headers, None, &secrets)?;
            let mut issues = Vec::new();
            if let Some(items) = value["issues"].as_array() {
                for item in items {
                    let key = str_or(item, "key", "");
                    let id = {
                        let id = id_string(&item["id"]);
                        if id.is_empty() { key.clone() } else { id }
                    };
                    let fields = &item["fields"];
                    let title = str_or(fields, "summary", "");
                    let state = str_or(&fields["status"], "name", "");
                    let description = adf_to_text(&fields["description"]);
                    let url = if key.is_empty() {
                        String::new()
                    } else {
                        format!("https://{host}/browse/{}", enc(&key))
                    };
                    issues.push(make_issue(&id, &key, &title, &state, &url, &description));
                }
            }
            let states = match jira_fetch_statuses(&base, &headers, &project_key, &secrets) {
                Ok(states) if !states.is_empty() => states,
                _ => {
                    let mut fallback = Vec::new();
                    let mut seen = HashSet::new();
                    for issue in &issues {
                        let name = issue["state"].as_str().unwrap_or("");
                        if !name.is_empty() && seen.insert(name.to_string()) {
                            fallback.push(make_state(name, name));
                        }
                    }
                    fallback
                }
            };
            Ok(list_value(issues, states))
        }
        "create" => {
            let project_key = jira_key(scope, "Jira project key")?;
            let title = required_text(body, "title", "Title is required.", MAX_TITLE)?;
            let description = checked_text(body, "description")?;
            let mut fields = json!({
                "project": {"key": project_key},
                "issuetype": {"name": "Task"},
                "summary": title,
            });
            if let Some(description) = description {
                if !description.trim().is_empty() {
                    fields["description"] = adf_document(&description);
                }
            }
            let payload = json!({"fields": fields});
            let url = format!("{base}/rest/api/3/issue");
            jira_send("POST", &url, &headers, Some(&payload), &secrets)?;
            Ok(ok_value())
        }
        "comment" => {
            let id = jira_key(&id_text(body)?, "issue id")?;
            let comment = required_text(body, "comment", "Comment is required.", MAX_INPUT_TEXT)?;
            let payload = json!({"body": adf_document(&comment)});
            let url = format!("{base}/rest/api/3/issue/{}/comment", enc(&id));
            jira_send("POST", &url, &headers, Some(&payload), &secrets)?;
            Ok(ok_value())
        }
        "status" => {
            let id = jira_key(&id_text(body)?, "issue id")?;
            let transitions = jira_fetch_transitions(&base, &headers, &id, &secrets)?;
            let states: Vec<Value> = transitions
                .iter()
                .map(|t| make_state(&t.id, &t.name))
                .collect();
            let Some(want) = state_text(body)? else {
                return Ok(states_value(states));
            };
            let found = transitions.iter().find(|t| {
                t.id == want
                    || t.name.eq_ignore_ascii_case(&want)
                    || t.to_name.eq_ignore_ascii_case(&want)
            });
            let Some(transition) = found else {
                return Ok(states_value(states));
            };
            let payload = json!({"transition": {"id": transition.id}});
            let url = format!("{base}/rest/api/3/issue/{}/transitions", enc(&id));
            jira_send("POST", &url, &headers, Some(&payload), &secrets)?;
            Ok(ok_value())
        }
        _ => Err("Unsupported issue tracker action.".into()),
    }
}

// ----------------------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::{TcpListener, TcpStream},
        sync::{Arc, Mutex},
        thread::{self, JoinHandle},
    };

    #[derive(Clone, Debug)]
    struct Caught {
        method: String,
        path: String,
        headers: Vec<(String, String)>,
        body: String,
    }

    struct MockServer {
        base: String,
        caught: Arc<Mutex<Vec<Caught>>>,
        stop: Arc<std::sync::atomic::AtomicBool>,
        handle: Option<JoinHandle<()>>,
    }

    impl MockServer {
        fn start(handler: impl Fn(&Caught) -> (u16, String) + Send + Sync + 'static) -> MockServer {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let port = listener.local_addr().unwrap().port();
            let caught = Arc::new(Mutex::new(Vec::new()));
            let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let handler = Arc::new(handler);
            let caught_thread = caught.clone();
            let stop_thread = stop.clone();
            let handle = thread::spawn(move || {
                while !stop_thread.load(std::sync::atomic::Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let caught_req = Arc::clone(&caught_thread);
                            let handler = Arc::clone(&handler);
                            thread::spawn(move || handle_connection(stream, caught_req, handler));
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(2));
                        }
                        Err(_) => break,
                    }
                }
            });
            MockServer {
                base: format!("http://127.0.0.1:{port}"),
                caught,
                stop,
                handle: Some(handle),
            }
        }

        fn requests(&self) -> Vec<Caught> {
            self.caught.lock().unwrap().clone()
        }
    }

    impl Drop for MockServer {
        fn drop(&mut self) {
            self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
            let _ = TcpStream::connect(self.base.trim_start_matches("http://"));
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        }
    }

    fn handle_connection(
        stream: TcpStream,
        caught: Arc<Mutex<Vec<Caught>>>,
        handler: Arc<dyn Fn(&Caught) -> (u16, String) + Send + Sync>,
    ) {
        // macOS inherits nonblocking mode from the listener. The mock uses blocking
        // reads and write_all, including responses larger than the socket buffer.
        stream.set_nonblocking(false).unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
        let mut writer = match stream.try_clone() {
            Ok(s) => s,
            Err(_) => return,
        };
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let mut parts = line.split_whitespace();
        let method = parts.next().unwrap_or("").to_string();
        let path = parts.next().unwrap_or("").to_string();
        let mut headers = Vec::new();
        let mut content_length = 0usize;
        loop {
            let mut header = String::new();
            if reader.read_line(&mut header).unwrap_or(0) == 0 {
                break;
            }
            let trimmed = header.trim_end_matches(['\r', '\n']);
            if trimmed.is_empty() {
                break;
            }
            if let Some((name, value)) = trimmed.split_once(':') {
                let name_lower = name.trim().to_ascii_lowercase();
                let value = value.trim().to_string();
                if name_lower == "content-length" {
                    content_length = value.parse().unwrap_or(0).min(MAX_REQUEST_BODY + 1024);
                }
                headers.push((name_lower, value));
            }
        }
        let mut body = vec![0u8; content_length];
        if content_length > 0 {
            let _ = reader.read_exact(&mut body);
        }
        let caught_req = Caught {
            method,
            path,
            headers,
            body: String::from_utf8_lossy(&body).to_string(),
        };
        caught.lock().unwrap().push(caught_req.clone());
        let (status, response_body) = handler(&caught_req);
        let response = format!(
            "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            response_body.len()
        );
        let _ = writer.write_all(response.as_bytes());
        let _ = writer.write_all(response_body.as_bytes());
    }

    fn header_value<'a>(req: &'a Caught, name: &str) -> Option<&'a str> {
        req.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    #[test]
    fn url_encoding_is_rfc3986() {
        assert_eq!(enc("group/sub repo"), "group%2Fsub%20repo");
        assert_eq!(enc("a+b&c=d"), "a%2Bb%26c%3Dd");
        assert_eq!(enc("safe-._~"), "safe-._~");
        assert_eq!(enc("é"), "%C3%A9");
    }

    #[test]
    fn rejects_unknown_provider_action_and_missing_token() {
        let body = json!({"action": "list"});
        assert_eq!(
            request("nope", "a/b", "token", "", "", &body).unwrap_err(),
            "Unsupported issue tracker provider."
        );
        assert_eq!(
            request(
                "github",
                "a/b",
                "token",
                "",
                "",
                &json!({"action": "explode"})
            )
            .unwrap_err(),
            "Unsupported issue tracker action."
        );
        assert_eq!(
            request("github", "a/b", "   ", "", "", &body).unwrap_err(),
            "GitHub token is missing."
        );
    }

    #[test]
    fn github_list_parses_issues_and_ignores_pull_requests() {
        let server = MockServer::start(|req| {
            assert_eq!(req.method, "GET");
            assert!(
                req.path
                    .starts_with("/repos/acme/widgets/issues?state=all&per_page=50")
            );
            assert_eq!(header_value(req, "authorization"), Some("Bearer gh-secret"));
            assert_eq!(
                header_value(req, "x-github-api-version"),
                Some("2022-11-28")
            );
            (
                200,
                json!([
                    {
                        "number": 7,
                        "title": "Fix login",
                        "state": "open",
                        "html_url": "https://github.com/acme/widgets/issues/7",
                        "body": "Steps to reproduce"
                    },
                    {
                        "number": 8,
                        "title": "A PR",
                        "state": "open",
                        "html_url": "https://github.com/acme/widgets/pull/8",
                        "body": null,
                        "pull_request": {"url": "x"}
                    }
                ])
                .to_string(),
            )
        });
        let out = request_with_base(
            "github",
            "acme/widgets",
            "gh-secret",
            "",
            "",
            &json!({"action": "list"}),
            Some(&server.base),
        )
        .unwrap();
        assert_eq!(out["issues"].as_array().unwrap().len(), 1);
        assert_eq!(out["issues"][0]["id"], "7");
        assert_eq!(out["issues"][0]["key"], "#7");
        assert_eq!(out["issues"][0]["title"], "Fix login");
        assert_eq!(out["issues"][0]["state"], "open");
        assert_eq!(out["issues"][0]["description"], "Steps to reproduce");
        assert_eq!(out["states"][0]["id"], "open");
        assert_eq!(out["states"][1]["id"], "closed");
        assert_eq!(server.requests().len(), 1);
    }

    #[test]
    fn github_search_encodes_query_and_creates_comments_updates_status() {
        let server = MockServer::start(|req| {
            match (req.method.as_str(), req.path.as_str()) {
            ("GET", path) if path.starts_with("/search/issues?q=") => (
                200,
                json!({"items": [{"number": 3, "title": "Found", "state": "closed", "html_url": "https://github.com/acme/widgets/issues/3", "body": ""}]}).to_string(),
            ),
            ("POST", "/repos/acme/widgets/issues") => (201, json!({"number": 9}).to_string()),
            ("POST", "/repos/acme/widgets/issues/9/comments") => (201, json!({"id": 1}).to_string()),
            ("PATCH", "/repos/acme/widgets/issues/9") => (200, json!({"number": 9}).to_string()),
            _ => (404, json!({"message": "not found"}).to_string()),
        }
        });
        let listed = request_with_base(
            "github",
            "acme/widgets",
            "tok",
            "",
            "",
            &json!({"action": "list", "query": "fix bug & more"}),
            Some(&server.base),
        )
        .unwrap();
        assert_eq!(listed["issues"][0]["id"], "3");
        let first = server.requests().remove(0);
        assert_eq!(
            first.path,
            "/search/issues?q=repo%3Aacme%2Fwidgets%20is%3Aissue%20fix%20bug%20%26%20more&per_page=50"
        );

        let created = request_with_base(
            "github",
            "acme/widgets",
            "tok",
            "",
            "",
            &json!({"action": "create", "title": "New", "description": "Body"}),
            Some(&server.base),
        )
        .unwrap();
        assert_eq!(created, json!({"ok": true}));
        let req = server.requests().pop().unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&req.body).unwrap(),
            json!({"title": "New", "body": "Body"})
        );

        let comment = request_with_base(
            "github",
            "acme/widgets",
            "tok",
            "",
            "",
            &json!({"action": "comment", "id": "#9", "comment": "Hello"}),
            Some(&server.base),
        )
        .unwrap();
        assert_eq!(comment, json!({"ok": true}));
        let req = server.requests().pop().unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&req.body).unwrap(),
            json!({"body": "Hello"})
        );

        let status = request_with_base(
            "github",
            "acme/widgets",
            "tok",
            "",
            "",
            &json!({"action": "status", "id": "9", "state": "closed"}),
            Some(&server.base),
        )
        .unwrap();
        assert_eq!(status, json!({"ok": true}));
        let req = server.requests().pop().unwrap();
        assert_eq!(req.method, "PATCH");
        assert_eq!(
            serde_json::from_str::<Value>(&req.body).unwrap(),
            json!({"state": "closed"})
        );

        let discover = request_with_base(
            "github",
            "acme/widgets",
            "tok",
            "",
            "",
            &json!({"action": "status", "id": "9"}),
            Some(&server.base),
        )
        .unwrap();
        assert_eq!(discover["states"][0]["id"], "open");
        assert_eq!(discover["states"][1]["id"], "closed");
    }

    #[test]
    fn github_rejects_unsafe_scope_and_id() {
        let err = request_with_base(
            "github",
            "acme/../evil",
            "tok",
            "",
            "",
            &json!({"action": "list"}),
            Some("http://127.0.0.1:1"),
        )
        .unwrap_err();
        assert_eq!(err, "Invalid repository scope.");
        let err = request_with_base(
            "github",
            "acme/widgets",
            "tok",
            "",
            "",
            &json!({"action": "comment", "id": "1/../../x", "comment": "hi"}),
            Some("http://127.0.0.1:1"),
        )
        .unwrap_err();
        assert_eq!(err, "Invalid issue id.");
    }

    #[test]
    fn gitlab_list_uses_encoded_project_path_and_mutations_use_expected_fields() {
        let server = MockServer::start(|req| {
            match (req.method.as_str(), req.path.as_str()) {
            ("GET", path) if path.starts_with("/projects/group%2Fsub%2Frepo/issues?") => (
                200,
                json!([
                    {"iid": 12, "title": "Dark mode", "state": "opened", "web_url": "https://gitlab.com/group/sub/repo/-/issues/12", "description": "Details"},
                    {"id": 99, "title": "no iid"}
                ])
                .to_string(),
            ),
            ("POST", "/projects/group%2Fsub%2Frepo/issues") => (201, json!({"iid": 13}).to_string()),
            ("POST", "/projects/group%2Fsub%2Frepo/issues/12/notes") => (201, json!({"id": 1}).to_string()),
            ("PUT", "/projects/group%2Fsub%2Frepo/issues/12") => (200, json!({"iid": 12}).to_string()),
            _ => (404, json!({"message": "not found"}).to_string()),
        }
        });
        let listed = request_with_base(
            "gitlab.com",
            "group/sub/repo",
            "gl-secret",
            "",
            "",
            &json!({"action": "list", "query": "dark mode"}),
            Some(&server.base),
        )
        .unwrap();
        assert_eq!(listed["issues"].as_array().unwrap().len(), 1);
        assert_eq!(listed["issues"][0]["id"], "12");
        assert_eq!(listed["issues"][0]["key"], "#12");
        assert_eq!(listed["issues"][0]["state"], "opened");
        assert_eq!(
            listed["issues"][0]["url"],
            "https://gitlab.com/group/sub/repo/-/issues/12"
        );
        assert_eq!(listed["states"][0]["id"], "opened");
        let req = server.requests().remove(0);
        assert_eq!(header_value(&req, "private-token"), Some("gl-secret"));
        assert!(req.path.ends_with("&search=dark%20mode"));

        let created = request_with_base(
            "gitlab.com",
            "group/sub/repo",
            "gl-secret",
            "",
            "",
            &json!({"action": "create", "title": "Feature", "description": "Spec"}),
            Some(&server.base),
        )
        .unwrap();
        assert_eq!(created, json!({"ok": true}));
        let req = server.requests().pop().unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&req.body).unwrap(),
            json!({"title": "Feature", "description": "Spec"})
        );

        let commented = request_with_base(
            "gitlab.com",
            "group/sub/repo",
            "gl-secret",
            "",
            "",
            &json!({"action": "comment", "id": "12", "comment": "Looks good"}),
            Some(&server.base),
        )
        .unwrap();
        assert_eq!(commented, json!({"ok": true}));
        let req = server.requests().pop().unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&req.body).unwrap(),
            json!({"body": "Looks good"})
        );

        let closed = request_with_base(
            "gitlab.com",
            "group/sub/repo",
            "gl-secret",
            "",
            "",
            &json!({"action": "status", "id": "12", "state": "closed"}),
            Some(&server.base),
        )
        .unwrap();
        assert_eq!(closed, json!({"ok": true}));
        let req = server.requests().pop().unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&req.body).unwrap(),
            json!({"state_event": "close"})
        );

        let reopened = request_with_base(
            "gitlab.com",
            "group/sub/repo",
            "gl-secret",
            "",
            "",
            &json!({"action": "status", "id": "12", "state": "opened"}),
            Some(&server.base),
        )
        .unwrap();
        assert_eq!(reopened, json!({"ok": true}));
        let req = server.requests().pop().unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&req.body).unwrap(),
            json!({"state_event": "reopen"})
        );
    }

    #[test]
    fn linear_list_and_mutations_parse_graphql_and_surface_errors() {
        let server = MockServer::start(|req| {
            assert_eq!(req.method, "POST");
            assert_eq!(header_value(req, "authorization"), Some("lin_api_secret"));
            let body: Value = serde_json::from_str(&req.body).unwrap();
            let query = body["query"].as_str().unwrap();
            if query.contains("TeamIssues") {
                (
                    200,
                    json!({"data": {
                        "issues": {"nodes": [{
                            "id": "uuid-1",
                            "identifier": "ENG-42",
                            "title": "Ship tracker",
                            "state": {"id": "state-1", "name": "In Progress"},
                            "url": "https://linear.app/acme/issue/ENG-42",
                            "description": "Do the thing"
                        }]},
                        "teams": {"nodes": [{"id": "team-uuid", "states": {"nodes": [
                            {"id": "state-1", "name": "In Progress"},
                            {"id": "state-2", "name": "Done"}
                        ]}}]}
                    }})
                    .to_string(),
                )
            } else if query.contains("TeamInfo") {
                (
                    200,
                    json!({"data": {"teams": {"nodes": [{"id": "team-uuid", "states": {"nodes": [
                        {"id": "state-1", "name": "In Progress"},
                        {"id": "state-2", "name": "Done"}
                    ]}}]}}})
                    .to_string(),
                )
            } else if query.contains("IssueAndStates") {
                (
                    200,
                    json!({"data": {
                        "issue": {"id": "uuid-1"},
                        "teams": {"nodes": [{"id": "team-uuid", "states": {"nodes": [
                            {"id": "state-1", "name": "In Progress"},
                            {"id": "state-2", "name": "Done"}
                        ]}}]}
                    }})
                    .to_string(),
                )
            } else if query.contains("IssueId") {
                (
                    200,
                    json!({"data": {"issue": {"id": "uuid-1"}}}).to_string(),
                )
            } else if query.contains("CreateIssue") {
                let input = &body["variables"]["input"];
                assert_eq!(input["teamId"], "team-uuid");
                assert_eq!(input["title"], "New issue");
                (
                    200,
                    json!({"data": {"issueCreate": {"success": true}}}).to_string(),
                )
            } else if query.contains("AddComment") {
                assert_eq!(body["variables"]["input"]["issueId"], "uuid-1");
                assert_eq!(body["variables"]["input"]["body"], "Hi");
                (
                    200,
                    json!({"data": {"commentCreate": {"success": true}}}).to_string(),
                )
            } else if query.contains("UpdateIssue") {
                assert_eq!(body["variables"]["id"], "uuid-1");
                assert_eq!(body["variables"]["input"]["stateId"], "state-2");
                (
                    200,
                    json!({"data": {"issueUpdate": {"success": true}}}).to_string(),
                )
            } else if query.contains("Broken") {
                (
                    200,
                    json!({"errors": [{"message": "bad query with lin_api_secret"}]}).to_string(),
                )
            } else {
                (400, json!({"message": "unexpected"}).to_string())
            }
        });

        let listed = request_with_base(
            "linear",
            "ENG",
            "lin_api_secret",
            "",
            "",
            &json!({"action": "list", "query": "tracker"}),
            Some(&format!("{}/graphql", server.base)),
        )
        .unwrap();
        assert_eq!(listed["issues"][0]["id"], "uuid-1");
        assert_eq!(listed["issues"][0]["key"], "ENG-42");
        assert_eq!(listed["issues"][0]["state"], "In Progress");
        assert_eq!(listed["issues"][0]["description"], "Do the thing");
        assert_eq!(listed["states"][1]["name"], "Done");
        let first = server.requests().remove(0);
        let sent: Value = serde_json::from_str(&first.body).unwrap();
        assert_eq!(sent["variables"]["filter"]["team"]["key"]["eq"], "ENG");
        assert_eq!(
            sent["variables"]["filter"]["or"][0]["title"]["containsIgnoreCase"],
            "tracker"
        );

        let created = request_with_base(
            "linear",
            "ENG",
            "lin_api_secret",
            "",
            "",
            &json!({"action": "create", "title": "New issue", "description": "Desc"}),
            Some(&format!("{}/graphql", server.base)),
        )
        .unwrap();
        assert_eq!(created, json!({"ok": true}));

        let commented = request_with_base(
            "linear",
            "ENG",
            "lin_api_secret",
            "",
            "",
            &json!({"action": "comment", "id": "ENG-42", "comment": "Hi"}),
            Some(&format!("{}/graphql", server.base)),
        )
        .unwrap();
        assert_eq!(commented, json!({"ok": true}));

        let status = request_with_base(
            "linear",
            "ENG",
            "lin_api_secret",
            "",
            "",
            &json!({"action": "status", "id": "ENG-42", "state": "Done"}),
            Some(&format!("{}/graphql", server.base)),
        )
        .unwrap();
        assert_eq!(status, json!({"ok": true}));

        let states = request_with_base(
            "linear",
            "ENG",
            "lin_api_secret",
            "",
            "",
            &json!({"action": "status"}),
            Some(&format!("{}/graphql", server.base)),
        )
        .unwrap();
        assert_eq!(states["states"][0]["id"], "state-1");

        // Unknown state returns available states rather than mutating.
        let unknown = request_with_base(
            "linear",
            "ENG",
            "lin_api_secret",
            "",
            "",
            &json!({"action": "status", "id": "ENG-42", "state": "Nope"}),
            Some(&format!("{}/graphql", server.base)),
        )
        .unwrap();
        assert_eq!(unknown["states"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn linear_graphql_errors_are_redacted() {
        let server = MockServer::start(|_| {
            (
                200,
                json!({"errors": [{"message": "bad query with lin_api_secret"}]}).to_string(),
            )
        });
        let err = request_with_base(
            "linear",
            "ENG",
            "lin_api_secret",
            "",
            "",
            &json!({"action": "list"}),
            Some(&format!("{}/graphql", server.base)),
        )
        .unwrap_err();
        assert!(err.contains("HTTP") || err.contains("error"));
        assert!(!err.contains("lin_api_secret"));
        assert!(err.contains("[redacted]"));
    }

    #[test]
    fn jira_validates_site_strictly() {
        for bad in [
            "",
            "atlassian.net",
            ".atlassian.net",
            "https://acme.atlassian.net",
            "acme.atlassian.net/",
            "acme.atlassian.net.evil.com",
            "evil-acme.atlassian.netx",
            "-acme.atlassian.net",
            "acme_me.atlassian.net",
            "a.b.atlassian.net",
        ] {
            let err = request(
                "jira",
                "PROJ",
                "tok",
                "me@example.com",
                bad,
                &json!({"action": "list"}),
            )
            .unwrap_err();
            assert_eq!(
                err, "Invalid Jira site. Use a *.atlassian.net host.",
                "site={bad:?}"
            );
        }
    }

    #[test]
    fn jira_list_parses_adf_and_lists_statuses() {
        let server = MockServer::start(|req| {
            assert_eq!(
                header_value(req, "authorization"),
                Some("Basic bWVAZXhhbXBsZS5jb206amlyYS1zZWNyZXQ=")
            );
            if req.method == "GET" && req.path.starts_with("/rest/api/3/search/jql?") {
                assert!(
                    req.path
                        .contains("jql=project%20%3D%20%22PROJ%22%20AND%20%28summary%20~%20")
                );
                assert!(req.path.contains("maxResults=50"));
                (
                    200,
                    json!({"issues": [{
                        "id": "10001",
                        "key": "PROJ-1",
                        "fields": {
                            "summary": "Fix crash",
                            "status": {"id": "3", "name": "In Progress"},
                            "description": {"type": "doc", "version": 1, "content": [
                                {"type": "paragraph", "content": [{"type": "text", "text": "First line"}]},
                                {"type": "paragraph", "content": [{"type": "text", "text": "Second line"}]}
                            ]}
                        }
                    }]})
                    .to_string(),
                )
            } else if req.method == "GET" && req.path == "/rest/api/3/project/PROJ/statuses" {
                (
                    200,
                    json!([
                        {"name": "Task", "statuses": [
                            {"id": "1", "name": "To Do"},
                            {"id": "3", "name": "In Progress"}
                        ]},
                        {"name": "Bug", "statuses": [
                            {"id": "3", "name": "In Progress"},
                            {"id": "5", "name": "Done"}
                        ]}
                    ])
                    .to_string(),
                )
            } else {
                (404, json!({"errorMessages": ["not found"]}).to_string())
            }
        });
        let out = request_with_base(
            "jira",
            "PROJ",
            "jira-secret",
            "me@example.com",
            "acme.atlassian.net",
            &json!({"action": "list", "query": "crash \"now\""}),
            Some(&server.base),
        )
        .unwrap();
        assert_eq!(out["issues"][0]["id"], "10001");
        assert_eq!(out["issues"][0]["key"], "PROJ-1");
        assert_eq!(out["issues"][0]["state"], "In Progress");
        assert_eq!(
            out["issues"][0]["url"],
            "https://acme.atlassian.net/browse/PROJ-1"
        );
        assert_eq!(out["issues"][0]["description"], "First line\nSecond line");
        assert_eq!(out["states"].as_array().unwrap().len(), 3);
        assert_eq!(out["states"][0], json!({"id": "1", "name": "To Do"}));
        assert_eq!(out["states"][2], json!({"id": "5", "name": "Done"}));
    }

    #[test]
    fn jira_status_lists_transitions_and_applies_matching_transition() {
        let server = MockServer::start(|req| {
            match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/rest/api/3/issue/PROJ-1/transitions") => (
                200,
                json!({"transitions": [
                    {"id": "21", "name": "Start Progress", "to": {"id": "3", "name": "In Progress"}},
                    {"id": "31", "name": "Done", "to": {"id": "5", "name": "Done"}}
                ]})
                .to_string(),
            ),
            ("POST", "/rest/api/3/issue/PROJ-1/transitions") => (204, String::new()),
            _ => (404, json!({"errorMessages": ["not found"]}).to_string()),
        }
        });
        let transitions = request_with_base(
            "jira",
            "PROJ",
            "jira-secret",
            "me@example.com",
            "acme.atlassian.net",
            &json!({"action": "status", "id": "PROJ-1"}),
            Some(&server.base),
        )
        .unwrap();
        assert_eq!(
            transitions["states"][0],
            json!({"id": "21", "name": "Start Progress"})
        );
        assert_eq!(
            transitions["states"][1],
            json!({"id": "31", "name": "Done"})
        );

        let updated = request_with_base(
            "jira",
            "PROJ",
            "jira-secret",
            "me@example.com",
            "acme.atlassian.net",
            &json!({"action": "status", "id": "PROJ-1", "state": "done"}),
            Some(&server.base),
        )
        .unwrap();
        assert_eq!(updated, json!({"ok": true}));
        let req = server.requests().pop().unwrap();
        assert_eq!(req.method, "POST");
        assert_eq!(
            serde_json::from_str::<Value>(&req.body).unwrap(),
            json!({"transition": {"id": "31"}})
        );

        // Unknown state returns the transition list instead of posting.
        let before_posts = server
            .requests()
            .iter()
            .filter(|r| r.method == "POST")
            .count();
        let unknown = request_with_base(
            "jira",
            "PROJ",
            "jira-secret",
            "me@example.com",
            "acme.atlassian.net",
            &json!({"action": "status", "id": "PROJ-1", "state": "Nonexistent"}),
            Some(&server.base),
        )
        .unwrap();
        assert_eq!(unknown["states"].as_array().unwrap().len(), 2);
        assert_eq!(
            server
                .requests()
                .iter()
                .filter(|r| r.method == "POST")
                .count(),
            before_posts
        );
    }

    #[test]
    fn jira_creates_and_comments_with_adf() {
        let server = MockServer::start(|req| match (req.method.as_str(), req.path.as_str()) {
            ("POST", "/rest/api/3/issue") => (201, json!({"id": "1", "key": "PROJ-2"}).to_string()),
            ("POST", "/rest/api/3/issue/PROJ-1/comment") => (201, json!({"id": "2"}).to_string()),
            _ => (404, json!({"errorMessages": ["not found"]}).to_string()),
        });
        let created = request_with_base(
            "jira",
            "PROJ",
            "jira-secret",
            "me@example.com",
            "acme.atlassian.net",
            &json!({"action": "create", "title": "New", "description": "Line one\nLine two"}),
            Some(&server.base),
        )
        .unwrap();
        assert_eq!(created, json!({"ok": true}));
        let req = server.requests().remove(0);
        let body: Value = serde_json::from_str(&req.body).unwrap();
        assert_eq!(body["fields"]["project"]["key"], "PROJ");
        assert_eq!(body["fields"]["issuetype"]["name"], "Task");
        assert_eq!(body["fields"]["summary"], "New");
        assert_eq!(body["fields"]["description"]["type"], "doc");
        assert_eq!(
            body["fields"]["description"]["content"][1]["content"][0]["text"],
            "Line two"
        );

        let commented = request_with_base(
            "jira",
            "PROJ",
            "jira-secret",
            "me@example.com",
            "acme.atlassian.net",
            &json!({"action": "comment", "id": "PROJ-1", "comment": "A comment"}),
            Some(&server.base),
        )
        .unwrap();
        assert_eq!(commented, json!({"ok": true}));
        let req = server.requests().pop().unwrap();
        let body: Value = serde_json::from_str(&req.body).unwrap();
        assert_eq!(body["body"]["type"], "doc");
        assert_eq!(
            body["body"]["content"][0]["content"][0]["text"],
            "A comment"
        );
    }

    #[test]
    fn redirects_are_refused_and_errors_redact_secrets() {
        let target_hits = Arc::new(Mutex::new(0usize));
        let hits = target_hits.clone();
        let target = MockServer::start(move |_| {
            *hits.lock().unwrap() += 1;
            (200, "[]".to_string())
        });
        let redirect_target = target.base.clone();
        let server = MockServer::start(move |_| (302, format!("{{\"message\":\"redirect\"}}")));
        let _ = redirect_target;
        let err = request_with_base(
            "github",
            "acme/widgets",
            "gh-secret-token",
            "",
            "",
            &json!({"action": "list"}),
            Some(&server.base),
        )
        .unwrap_err();
        assert!(err.contains("redirect") || err.contains("HTTP 302"));
        assert_eq!(server.requests().len(), 1);
        assert_eq!(*target_hits.lock().unwrap(), 0);

        let leak = MockServer::start(|_| {
            (
                401,
                json!({"message": "Bad token gh-secret-token for me@example.com"}).to_string(),
            )
        });
        let err = request_with_base(
            "github",
            "acme/widgets",
            "gh-secret-token",
            "",
            "",
            &json!({"action": "list"}),
            Some(&leak.base),
        )
        .unwrap_err();
        assert!(!err.contains("gh-secret-token"));
        assert!(!err.contains("me@example.com"));
        assert!(err.contains("[redacted]"));
        assert!(err.contains("401"));

        let jira_leak = MockServer::start(|_| {
            (
                403,
                json!({"errorMessages": ["denied for jira-secret and me@example.com"]}).to_string(),
            )
        });
        let err = request_with_base(
            "jira",
            "PROJ",
            "jira-secret",
            "me@example.com",
            "acme.atlassian.net",
            &json!({"action": "list"}),
            Some(&jira_leak.base),
        )
        .unwrap_err();
        assert!(!err.contains("jira-secret"));
        assert!(!err.contains("me@example.com"));
        assert!(!err.contains("bWVAZXhhbXBsZS5jb206amlyYS1zZWNyZXQ="));
    }

    #[test]
    fn response_size_is_bounded() {
        let server = MockServer::start(|_| {
            let huge = "x".repeat(MAX_RESPONSE + 10);
            (200, format!("{{\"message\":\"{huge}\"}}"))
        });
        let err = request_with_base(
            "github",
            "acme/widgets",
            "tok",
            "",
            "",
            &json!({"action": "list"}),
            Some(&server.base),
        )
        .unwrap_err();
        assert!(err.contains("too large"));
    }

    #[test]
    fn input_bounds_and_required_fields() {
        let body = json!({"action": "create", "title": "   "});
        let err = request_with_base(
            "github",
            "a/b",
            "tok",
            "",
            "",
            &body,
            Some("http://127.0.0.1:1"),
        )
        .unwrap_err();
        assert_eq!(err, "Title is required.");
        let long = "a".repeat(MAX_INPUT_TEXT + 1);
        let body = json!({"action": "comment", "id": "1", "comment": long});
        let err = request_with_base(
            "github",
            "a/b",
            "tok",
            "",
            "",
            &body,
            Some("http://127.0.0.1:1"),
        )
        .unwrap_err();
        assert_eq!(err, "Text field is too long.");
        let body = json!({"action": "list", "query": "a".repeat(MAX_QUERY + 1)});
        let err = request_with_base(
            "github",
            "a/b",
            "tok",
            "",
            "",
            &body,
            Some("http://127.0.0.1:1"),
        )
        .unwrap_err();
        assert_eq!(err, "Search query is too long.");
        let err = request_with_base(
            "jira",
            "PROJ",
            "tok",
            "",
            "acme.atlassian.net",
            &json!({"action": "list"}),
            Some("http://127.0.0.1:1"),
        )
        .unwrap_err();
        assert_eq!(err, "Jira email is required.");
    }
}
