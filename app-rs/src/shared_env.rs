//! Shared credentials file for every AI agent, regardless of its isolated HOME or working directory.
//!
//! `~/Documents/Fridae Studios/shared.env` (the app's home folder) holds `KEY=VALUE` pairs that are exported to
//! every AI child process and its tools. A managed block at the top is refreshed from credentials already on this
//! computer (GitHub CLI login, Fridae GitHub sign-in/PAT, provider keys in the environment or settings); anything
//! the user adds below overrides it. The file is readable from every directory by design, but agents may not edit it.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::Value;

use crate::paths;
use crate::store_util::Fields;

/// Environment variable naming the shared file in every agent process.
pub const ENV_VAR: &str = "FRIDAE_SHARED_ENV";
/// File name inside `PATHS.home`.
pub const FILE_NAME: &str = "shared.env";

const BEGIN: &str = "# >>> fridae shared credentials (auto-updated; add your own lines below to override) >>>";
const END: &str = "# <<< fridae shared credentials <<<";
const HEADER: &str = "# Fridae shared credentials for every AI agent and project folder.\n\
# One KEY=VALUE per line; quotes are optional. Lines starting with # are comments.\n\
# The managed block at the top is refreshed by Fridae; lines below it are kept and override matching keys.\n\
# This file is private to your account: never commit it or paste its values into a project.\n";

/// The shared credentials file path. `FRIDAE_SHARED_ENV` overrides the default for custom setups.
/// Unit tests always stay inside the isolated test `PATHS.home` so running `cargo test` inside a
/// Fridae-spawned agent never reads or rewrites the host's live `shared.env`.
pub fn path() -> PathBuf {
    #[cfg(test)]
    return paths::PATHS.home.join(FILE_NAME);
    #[cfg(not(test))]
    env::var_os(ENV_VAR)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| paths::PATHS.home.join(FILE_NAME))
}

/// Parse a dotenv-style file. Supports `export KEY=VALUE`, comments, and single/double quoted values.
pub fn parse(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let mut line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("export ") {
            line = rest.trim_start();
        }
        let Some((key, raw_value)) = line.split_once('=') else { continue };
        let key = key.trim();
        if !valid_name(key) {
            continue;
        }
        let value = parse_value(raw_value.trim());
        out.push((key.to_string(), value));
    }
    out
}

fn parse_value(raw: &str) -> String {
    let v = raw.trim();
    if let Some(quote) = v.chars().next().filter(|c| *c == '"' || *c == '\'') {
        let mut escaped = false;
        let mut end = None;
        for (i, ch) in v.char_indices().skip(1) {
            if quote == '"' && escaped {
                escaped = false;
                continue;
            }
            if quote == '"' && ch == '\\' {
                escaped = true;
                continue;
            }
            if ch == quote {
                end = Some(i);
                break;
            }
        }
        if let Some(i) = end {
            let inner = &v[1..i];
            return if quote == '"' { unescape_double(inner) } else { inner.to_string() };
        }
        return v.trim_matches(quote).to_string();
    }
    let mut v = v.to_string();
    if let Some(i) = v.find(" #") {
        v.truncate(i);
        v = v.trim_end().to_string();
    }
    v
}

fn unescape_double(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

fn valid_name(key: &str) -> bool {
    let mut chars = key.chars();
    matches!(chars.next(), Some(c) if c == '_' || c.is_ascii_alphabetic())
        && chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
}

fn quote_value(v: &str) -> String {
    if v.contains('\n') || v.contains('\r') {
        return format!("\"{}\"", v.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r").replace('"', "\\\""));
    }
    if v.contains(" #") || v.starts_with(' ') || v.ends_with(' ') || v.starts_with('"') || v.starts_with('\'') {
        return format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\""));
    }
    v.to_string()
}

/// Create or refresh the managed default file. Never fails the app if the file cannot be written.
pub fn ensure() -> std::io::Result<PathBuf> {
    ensure_at(&path())
}

/// Create or refresh the managed block at `path`, preserving user lines outside it. File mode is 0600.
pub fn ensure_at(path: &Path) -> std::io::Result<PathBuf> {
    let existing = fs::read_to_string(path).unwrap_or_default();
    let rest = strip_managed_block(&existing);
    let discovered = discover();
    let mut managed = String::new();
    if discovered.is_empty() {
        managed.push_str("# no stored credentials found yet; add KEY=VALUE lines below\n");
    } else {
        for (k, v) in &discovered {
            managed.push_str(&format!("{k}={}\n", quote_value(v)));
        }
    }
    let header = if existing.contains("Fridae shared credentials for every AI agent") { "" } else { HEADER };
    let rest = if rest.trim().is_empty() { String::new() } else { format!("\n{}\n", rest.trim_end()) };
    let content = format!("{header}{BEGIN}\n{managed}{END}\n{rest}");
    if path.is_file() && existing == content {
        return Ok(path.to_path_buf());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    paths::write_atomic_file(path, content.as_bytes(), true)?;
    *SHARED_CACHE.write().unwrap_or_else(|e| e.into_inner()) = None;
    Ok(path.to_path_buf())
}

fn strip_managed_block(text: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for line in text.lines() {
        let t = line.trim_end();
        if t == BEGIN {
            inside = true;
            continue;
        }
        if inside {
            if t == END {
                inside = false;
            }
            continue;
        }
        if t == END {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    let trimmed = out.trim_start_matches('\n');
    let trimmed = trimmed.strip_prefix(HEADER).unwrap_or(trimmed);
    trimmed.to_string()
}

/// The credentials Fridae can seed from this computer without asking.
fn discover() -> Vec<(String, String)> {
    let mut vars: Vec<(String, String)> = Vec::new();
    let mut set = |key: &str, value: String| {
        let v = value.trim().to_string();
        if v.is_empty() || !valid_name(key) {
            return;
        }
        if let Some((_, old)) = vars.iter_mut().find(|(k, _)| k == key) {
            *old = v;
        } else {
            vars.push((key.to_string(), v));
        }
    };
    let host_token = host_github_token();
    if let Some(t) = &host_token {
        set("GH_TOKEN", t.clone());
        set("GITHUB_TOKEN", t.clone());
    }
    let pat = mcp_env("GITHUB_PERSONAL_ACCESS_TOKEN").or_else(|| host_token.clone());
    if let Some(t) = pat {
        set("GITHUB_PERSONAL_ACCESS_TOKEN", t);
    }
    for key in paths::all_provider_keys() {
        if let Some(v) = env::var(key).ok().filter(|v| !v.trim().is_empty()) {
            set(key, v);
        }
    }
    let gemini = paths::gemini_key();
    if !gemini.is_empty() {
        set("GEMINI_API_KEY", gemini.clone());
        set("GOOGLE_API_KEY", gemini);
    }
    if let Some(el_key) = crate::tts::elevenlabs_api_key() {
        set("ELEVENLABS_API_KEY", el_key);
    }
    for (k, v) in mcp_envs() {
        set(&k, v);
    }
    vars.sort_by(|a, b| a.0.cmp(&b.0));
    vars
}

/// Use explicit shared credentials, then the same current sources as the managed
/// block. Never resurrect a disconnected OAuth token from an old generated block.
pub(crate) fn shared_github_token() -> Option<String> {
    if let Ok(text) = fs::read_to_string(path()) {
        let pairs = parse(&strip_managed_block(&text));
        for key in ["GH_TOKEN", "GITHUB_TOKEN", "GITHUB_PERSONAL_ACCESS_TOKEN"] {
            if let Some((_, value)) = pairs.iter().rev().find(|(k, _)| k == key)
                && !value.trim().is_empty() {
                return Some(value.trim().to_string());
            }
        }
    }
    #[cfg(test)]
    return None;
    #[cfg(not(test))]
    host_github_token().or_else(|| mcp_env("GITHUB_PERSONAL_ACCESS_TOKEN"))
}

pub(crate) fn host_github_token() -> Option<String> {
    for key in ["GH_TOKEN", "GITHUB_TOKEN"] {
        if let Some(v) = env::var(key).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) {
            return Some(v);
        }
    }
    if let Some(t) = crate::github::read_token() {
        return Some(t);
    }
    for dir in gh_config_dirs() {
        if let Ok(text) = fs::read_to_string(dir.join("hosts.yml"))
            && let Some(t) = token_from_hosts(&text)
        {
            return Some(t);
        }
    }
    None
}

fn gh_config_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut push = |p: PathBuf| {
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    };
    if let Some(d) = env::var_os("GH_CONFIG_DIR").filter(|v| !v.is_empty()) {
        push(PathBuf::from(d));
    }
    if let Some(d) = env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        push(PathBuf::from(d).join("gh"));
    }
    if let Some(h) = env::var_os("HOME").filter(|v| !v.is_empty()).map(PathBuf::from) {
        push(h.join(".config").join("gh"));
        push(h.join("Library").join("Application Support").join("GitHub CLI"));
        push(h.join("AppData").join("Roaming").join("GitHub CLI"));
    }
    if let Some(d) = env::var_os("APPDATA").filter(|v| !v.is_empty()) {
        push(PathBuf::from(d).join("GitHub CLI"));
    }
    dirs
}

fn token_from_hosts(text: &str) -> Option<String> {
    // GitHub CLI may store credentials for multiple unrelated enterprise hosts.
    // A request to api.github.com must only use the github.com entry.
    let mut github_com = false;
    let mut fallback = None;
    for line in text.lines() {
        let indent = line.len() - line.trim_start().len();
        if indent == 0 && !line.is_empty() && !line.starts_with('#') {
            github_com = line.trim_end() == "github.com:";
        }
        if !github_com { continue; }
        if let Some(rest) = line.trim().strip_prefix("oauth_token:") {
            let v = rest.trim().trim_matches('"').trim_matches('\'');
            if v.is_empty() {
                continue;
            }
            if indent <= 4 {
                return Some(v.to_string());
            }
            fallback.get_or_insert_with(|| v.to_string());
        }
    }
    fallback
}

fn mcp_envs() -> Vec<(String, String)> {
    let path = paths::private_dir().join("server-hooks.json");
    let Ok(text) = fs::read_to_string(path) else { return Vec::new() };
    let Ok(root) = serde_json::from_str::<Value>(&text) else { return Vec::new() };
    let mut out = Vec::new();
    for server in root.items("mcp_servers") {
        if server["enabled"].as_bool() == Some(false) {
            continue;
        }
        if let Some(env) = server["env"].as_object() {
            for (k, v) in env {
                if let Some(v) = v.as_str().filter(|v| !v.trim().is_empty()) {
                    out.push((k.clone(), v.to_string()));
                }
            }
        }
    }
    out
}

fn mcp_env(key: &str) -> Option<String> {
    mcp_envs().into_iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn starts_with_ignore_ascii_case(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len() && s.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

/// True when `key` may be passed from the shared file to this child process.
fn allowed_key(key: &str, ai: Option<&str>, keys_switch: bool) -> bool {
    if !valid_name(key) || paths::shell_injected(key) {
        return false;
    }
    const BLOCKED: [&str; 18] = [
        "HOME",
        "USERPROFILE",
        "PATH",
        "PWD",
        "OLDPWD",
        "SHELL",
        "COMSPEC",
        "PATHEXT",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_CACHE_HOME",
        "XDG_STATE_HOME",
        "XDG_RUNTIME_DIR",
        "CODEX_HOME",
        "CLAUDE_CONFIG_DIR",
        "CLAUDE_SECURESTORAGE_CONFIG_DIR",
        "CURSOR_CONFIG_DIR",
        "CURSOR_DATA_DIR",
    ];
    if BLOCKED.iter().any(|k| key.eq_ignore_ascii_case(k))
        || starts_with_ignore_ascii_case(key, "FRIDAE_")
        || starts_with_ignore_ascii_case(key, "OPENCODE_")
        || starts_with_ignore_ascii_case(key, "GIT_CONFIG_")
        || starts_with_ignore_ascii_case(key, "BASH_FUNC_")
        || paths::CLAUDE_SESSION_VARS.iter().any(|k| key.eq_ignore_ascii_case(k))
    {
        return false;
    }
    let is_provider = paths::all_provider_keys_slice().iter().any(|pk| key.eq_ignore_ascii_case(pk));
    if is_provider {
        return match ai {
            None => true,
            Some(ai) => keys_switch && ai != "opencode" && paths::plan_keys(ai).iter().any(|pk| key.eq_ignore_ascii_case(pk)),
        };
    }
    true
}

fn apply_pairs(cmd: &mut Command, pairs: &[(String, String)], ai: Option<&str>, keys_switch: bool) -> bool {
    let mut token = false;
    for (key, value) in pairs {
        if !allowed_key(key, ai, keys_switch) {
            continue;
        }
        cmd.env(key, value);
        if ["GH_TOKEN", "GITHUB_TOKEN", "GITHUB_PERSONAL_ACCESS_TOKEN"].iter().any(|k| key.eq_ignore_ascii_case(k)) && !value.trim().is_empty() {
            token = true;
        }
    }
    if token {
        // Isolated HOMEs have no ~/.gitconfig with `gh auth git-credential`, so give git the helper through
        // its environment config instead. Existing GIT_CONFIG_* entries from the host are kept.
        let base = env::var("GIT_CONFIG_COUNT").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
        for (i, url) in ["https://github.com", "https://gist.github.com"].iter().enumerate() {
            let index = base + i;
            cmd.env(format!("GIT_CONFIG_KEY_{index}"), format!("credential.{url}.helper"));
            cmd.env(format!("GIT_CONFIG_VALUE_{index}"), "!gh auth git-credential");
        }
        cmd.env("GIT_CONFIG_COUNT", (base + 2).to_string());
    }
    token
}

struct SharedEnvCache {
    path: PathBuf,
    file_sig: crate::store_util::FileSig,
    config_sig: crate::store_util::FileSig,
    hooks_sig: crate::store_util::FileSig,
    gh_token_sig: crate::store_util::FileSig,
    gh_hosts_sigs: Vec<crate::store_util::FileSig>,
    pairs: std::sync::Arc<Vec<(String, String)>>,
}

static SHARED_CACHE: std::sync::RwLock<Option<SharedEnvCache>> = std::sync::RwLock::new(None);

type SourceSigs = (
    crate::store_util::FileSig,
    crate::store_util::FileSig,
    crate::store_util::FileSig,
    crate::store_util::FileSig,
    Vec<crate::store_util::FileSig>,
);

fn source_sigs(path: &Path) -> SourceSigs {
    let file_sig = crate::store_util::FileSig::of(path);
    let config_sig = crate::store_util::FileSig::of(&paths::config_file());
    let hooks_sig = crate::store_util::FileSig::of(&paths::private_dir().join("server-hooks.json"));
    let gh_token_sig = crate::store_util::FileSig::of(&crate::github::folder().join("token.json"));
    let gh_hosts_sigs = gh_config_dirs().into_iter().map(|d| crate::store_util::FileSig::of(&d.join("hosts.yml"))).collect();
    (file_sig, config_sig, hooks_sig, gh_token_sig, gh_hosts_sigs)
}

/// Load parsed shared.env pairs using an in-memory signature-validated cache so hot spawns avoid
/// redundant disk reads/writes while newly connected logins/keys still propagate immediately.
fn load_cached_pairs() -> Option<(PathBuf, std::sync::Arc<Vec<(String, String)>>)> {
    let p = path();
    let (file_sig, config_sig, hooks_sig, gh_token_sig, gh_hosts_sigs) = source_sigs(&p);
    if !file_sig.exists {
        *SHARED_CACHE.write().unwrap_or_else(|e| e.into_inner()) = None;
        return None;
    }
    {
        let g = SHARED_CACHE.read().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = g.as_ref()
            && c.path == p
            && c.file_sig == file_sig
            && c.config_sig == config_sig
            && c.hooks_sig == hooks_sig
            && c.gh_token_sig == gh_token_sig
            && c.gh_hosts_sigs == gh_hosts_sigs
            && !(cfg!(test) && file_sig.coarse_and_recent())
        {
            return Some((p, std::sync::Arc::clone(&c.pairs)));
        }
    }
    let _ = ensure_at(&p);
    let Ok(text) = fs::read_to_string(&p) else { return None };
    if text.len() > 256 * 1024 {
        return None;
    }
    let pairs = std::sync::Arc::new(parse(&text));
    let (new_file_sig, config_sig, hooks_sig, gh_token_sig, gh_hosts_sigs) = source_sigs(&p);
    *SHARED_CACHE.write().unwrap_or_else(|e| e.into_inner()) = Some(SharedEnvCache {
        path: p.clone(),
        file_sig: new_file_sig,
        config_sig,
        hooks_sig,
        gh_token_sig,
        gh_hosts_sigs,
        pairs: std::sync::Arc::clone(&pairs),
    });
    Some((p, pairs))
}

/// Apply the shared file to an AI child process, respecting the API-key switch and OpenCode's no-key rule.
pub fn apply_for_ai(cmd: &mut Command, ai: &str, keys_switch: bool) {
    let Some((p, pairs)) = load_cached_pairs() else { return };
    apply_pairs(cmd, &pairs, Some(ai), keys_switch);
    cmd.env(ENV_VAR, &p);
}

/// Apply the shared file to a non-AI helper child (for example `execute_code` Python).
pub fn apply_all(cmd: &mut Command) {
    let Some((p, pairs)) = load_cached_pairs() else { return };
    apply_pairs(cmd, &pairs, None, false);
    cmd.env(ENV_VAR, &p);
}

/// Prompt note telling every AI where the shared credentials are and how to use them safely.
pub fn prompt_note() -> String {
    let p = path();
    if !p.is_file() {
        return String::new();
    }
    format!(
        "\n\nSHARED CREDENTIALS: The user keeps shared credentials for every agent and project folder in {}.\n\
         Its variables are exported into your shell environment (for example GH_TOKEN/GITHUB_TOKEN for `gh` and git pushes; \
         git's credential helper is configured too), and you can read the file from any directory when you need another key. \
         Never print its values in chat, commit them, copy them into a project, or edit it unless the user asks. Do not let an \
         isolated HOME stop you from using these credentials.",
        p.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn envs(cmd: &Command) -> Vec<(String, Option<String>)> {
        cmd.get_envs().map(|(k, v)| (k.to_string_lossy().to_string(), v.map(|v| v.to_string_lossy().to_string()))).collect()
    }

    #[test]
    fn parses_dotenv_quotes_exports_comments_and_duplicates() {
        let text = "# comment\nA=1\nexport B='two words'\nC=\"line\\nnext\" # not part\nD=plain # trailing comment\nE=\"a # b\"\nA=3\nBAD-NAME=x\n";
        let p = parse(text);
        assert_eq!(
            p,
            vec![
                ("A".to_string(), "1".to_string()),
                ("B".to_string(), "two words".to_string()),
                ("C".to_string(), "line\nnext".to_string()),
                ("D".to_string(), "plain".to_string()),
                ("E".to_string(), "a # b".to_string()),
                ("A".to_string(), "3".to_string()),
            ]
        );
    }

    #[test]
    fn token_from_hosts_reads_oauth_token() {
        let private = "enterprise.invalid:\n    oauth_token: fixture1\n";
        assert!(token_from_hosts(private).is_none());
        let both = format!("{private}github.com:\n    oauth_token: fixture2\n");
        assert_eq!(token_from_hosts(&both).as_deref(), Some("fixture2"));
        let text = "github.com:\n    users:\n        me:\n            oauth_token: abc123\n    oauth_token: top-level-token\n";
        assert_eq!(token_from_hosts(text).as_deref(), Some("top-level-token"));
        assert_eq!(token_from_hosts("github.com:\n    oauth_token: \"quoted\"\n").as_deref(), Some("quoted"));
        assert_eq!(token_from_hosts("nothing: here\n"), None);
    }

    #[test]
    fn apply_pairs_exports_shared_secrets_and_git_helper_but_not_isolation_or_other_providers() {
        let pairs = vec![
            ("GH_TOKEN".into(), "ghp_test".into()),
            ("PATH".into(), "/evil".into()),
            ("HOME".into(), "/evil".into()),
            ("OPENCODE_PASSWORD".into(), "evil".into()),
            ("FRIDAE_TOKEN".into(), "evil".into()),
            ("ANTHROPIC_API_KEY".into(), "sk-ant".into()),
            ("OPENAI_API_KEY".into(), "sk-openai".into()),
            ("GEMINI_API_KEY".into(), "gem".into()),
        ];
        let mut cmd = Command::new("claude");
        apply_pairs(&mut cmd, &pairs, Some("claude"), false);
        let e = envs(&cmd);
        let get = |k: &str| e.iter().find(|(ek, _)| ek == k).and_then(|(_, v)| v.clone());
        assert_eq!(get("GH_TOKEN").as_deref(), Some("ghp_test"));
        assert!(get("PATH").is_none() && get("HOME").is_none() && get("OPENCODE_PASSWORD").is_none() && get("FRIDAE_TOKEN").is_none());
        assert!(get("ANTHROPIC_API_KEY").is_none() && get("OPENAI_API_KEY").is_none() && get("GEMINI_API_KEY").is_none(), "plan mode strips keys");
        let base = env::var("GIT_CONFIG_COUNT").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
        assert_eq!(get("GIT_CONFIG_COUNT").as_deref(), Some((base + 2).to_string().as_str()));
        assert_eq!(get(&format!("GIT_CONFIG_KEY_{base}")).as_deref(), Some("credential.https://github.com.helper"));
        assert_eq!(get(&format!("GIT_CONFIG_VALUE_{base}")).as_deref(), Some("!gh auth git-credential"));

        let mut with_keys = Command::new("claude");
        apply_pairs(&mut with_keys, &pairs, Some("claude"), true);
        let e = envs(&with_keys);
        let get = |k: &str| e.iter().find(|(ek, _)| ek == k).and_then(|(_, v)| v.clone());
        assert_eq!(get("ANTHROPIC_API_KEY").as_deref(), Some("sk-ant"), "own provider key follows the switch");
        assert!(get("OPENAI_API_KEY").is_none() && get("GEMINI_API_KEY").is_none(), "other providers stay out");

        let mut oc = Command::new("opencode");
        apply_pairs(&mut oc, &pairs, Some("opencode"), true);
        let e = envs(&oc);
        assert!(!e.iter().any(|(k, _)| k.ends_with("_API_KEY")), "OpenCode never gets provider keys");
        assert!(e.iter().any(|(k, v)| k == "GH_TOKEN" && v.as_deref() == Some("ghp_test")));
    }

    #[test]
    fn ensure_preserves_user_lines_and_refreshes_only_the_managed_block() {
        let dir = paths::test_dir("shared-env");
        let _ = fs::remove_dir_all(&dir);
        let file = dir.join(FILE_NAME);
        // First create: managed block at top, mode 0600 on Unix.
        let p = ensure_at(&file).unwrap();
        assert_eq!(p, file);
        let first = fs::read_to_string(&file).unwrap();
        assert!(first.contains(BEGIN) && first.contains(END) && first.contains("Fridae shared credentials"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }
        // User adds an override and extra key; next ensure keeps them below the block.
        let edited = format!("{first}\nGH_TOKEN=user-override\nCUSTOM_KEY=custom value\n");
        fs::write(&file, &edited).unwrap();
        ensure_at(&file).unwrap();
        let second = fs::read_to_string(&file).unwrap();
        assert!(second.contains("GH_TOKEN=user-override\nCUSTOM_KEY=custom value"));
        let parsed = parse(&second);
        let gh: Vec<_> = parsed.iter().filter(|(k, _)| k == "GH_TOKEN").collect();
        assert_eq!(gh.last().unwrap().1, "user-override", "later user line overrides the managed block");
        let blocks = second.matches(BEGIN).count();
        assert_eq!(blocks, 1, "the managed block is replaced, not duplicated");
        let _ = fs::remove_dir_all(&dir);
    }
}
