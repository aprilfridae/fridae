//! Settings › About, "Copy diagnostic report": a few plain lines to paste into a bug report. The app's version, the
//! system, each AI's program (found or not, its version as its own files say, and whether it is signed in), Roblox
//! Studio and the plugin, Blender and git, and the errors chats showed since the app started. Every line is cleaned
//! first: no keys or tokens, no email addresses, no home folder and no user name. No AI program is run to make it.
use std::{collections::HashMap, fs, path::Path, sync::{LazyLock, Mutex}};

use regex::Regex;
use serde_json::{Value, json};

use crate::{
    agents::BUS,
    paths::{self, VERSION},
    plugin, store_util,
};

/// The most recent errors the report lists, and how much of each.
const ERRORS: usize = 15;
const ERROR_CHARS: usize = 400;

/// POST /api/diagnostic: the report as text, for the page to copy.
pub fn report() -> Value {
    json!({"ok": true, "text": text()})
}

fn text() -> String {
    let mut out = vec![
        format!("Fridae {VERSION}{}", if paths::packaged() { "" } else { " (run from source)" }),
        format!("System: {}", system()),
        String::new(),
        "AIs".into(),
    ];
    let (sign_in, default) = (crate::signin::state(), paths::default_ai());
    for ai in paths::AIS.iter().copied() {
        let found = match paths::find_ai(ai) {
            Some(program) => format!("found, version {}", version_of(ai, &program).unwrap_or_else(|| "not known".into())),
            None => "not found".into(),
        };
        let s = &sign_in[ai];
        let signed = match (s["offered"] == true, s["state"].as_str()) {
            (true, Some("in")) => ", signed in",
            (true, Some("out")) => ", signed out",
            (true, _) => ", sign-in not known",
            _ => "",
        };
        out.push(format!("- {}: {found}{signed}{}", name(ai), if ai == default { " (new chats start on it)" } else { "" }));
    }
    let p = plugin::status();
    let plugin_line = match p["installed_version"].as_str() {
        Some(v) => format!("version {v} installed, this app's is {}{}", p["wanted_version"].as_str().unwrap_or("?"), if p["connected"] == true { ", connected" } else { ", not connected" }),
        None => "not installed".into(),
    };
    let update = crate::update::state();
    let presence = |ok: bool, yes: &'static str| if ok { yes } else { "not found" };
    out.extend([
        String::new(),
        "Tools".into(),
        format!("- Roblox Studio's MCP server: {}", presence(paths::studio_mcp().is_some(), "on")),
        format!("- Studio plugin: {plugin_line}"),
        format!("- Blender: {}", presence(paths::find_blender().is_some(), "found")),
        format!("- Git: {}", presence(crate::projects::git_installed(), "found")),
        format!("- Updates: {}{}", update["status"].as_str().filter(|s| !s.is_empty()).unwrap_or("not checked"), update["error"].as_str().map(|e| format!(" ({e})")).unwrap_or_default()),
        String::new(),
    ]);
    let errors: Vec<String> = BUS.recent_errors().into_iter().map(|s| one_line(&s)).collect();
    if errors.is_empty() {
        out.push("Recent errors: none since the app started".into());
    } else {
        out.push(format!("Recent errors (the last {} since the app started, newest last)", errors.len().min(ERRORS)));
        out.extend(errors[errors.len().saturating_sub(ERRORS)..].iter().map(|e| format!("- {e}")));
    }
    let studio_errors = p["recent_errors"].as_u64().unwrap_or(0);
    if studio_errors > 0 {
        out.push(format!("Studio's output showed {studio_errors} errors in the last five minutes."));
    }
    clean(&out.join("\n"))
}

/// One error on one line, cut short.
fn one_line(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match flat.char_indices().nth(ERROR_CHARS) {
        Some((at, _)) => format!("{}...", &flat[..at]),
        None => flat,
    }
}

fn name(ai: &str) -> &'static str {
    match ai {
        "claude" => "Claude Code",
        "gemini" => "Gemini (Antigravity)",
        "cursor" => "Cursor",
        "opencode" => "OpenCode",
        "chatgpt" => "ChatGPT (Codex)",
        _ => "Another AI",
    }
}

/// The system and its version, read from the system's own files (nothing is run): "macOS 15.2 (aarch64)".
fn system() -> String {
    let named = if cfg!(target_os = "macos") {
        let plist = fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist").unwrap_or_default();
        static V: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<key>ProductVersion</key>\s*<string>([^<]+)</string>").unwrap());
        format!("macOS {}", V.captures(&plist).map(|c| c[1].to_string()).unwrap_or_default())
    } else if cfg!(target_os = "linux") {
        fs::read_to_string("/etc/os-release").unwrap_or_default().lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")).map(|v| v.trim_matches('"').to_string()).unwrap_or_else(|| "Linux".into())
    } else if cfg!(windows) {
        "Windows".into()
    } else {
        std::env::consts::OS.into()
    };
    format!("{} ({})", named.trim(), std::env::consts::ARCH)
}

/// An AI program's version from its own files, without running it: the npm package it belongs to (its package.json
/// beside or above the real file, or, for an npm shim such as Windows' `claude.cmd`, in the node_modules beside it),
/// else a version-like folder or file name on its real path (Claude Code's `versions/2.1.40`, Homebrew's
/// `Cellar/<name>/<version>`).
fn version_of(ai: &str, program: &Path) -> Option<String> {
    let real = fs::canonicalize(program).unwrap_or_else(|_| program.to_path_buf());
    if let Some(v) = real.ancestors().skip(1).take(3).find_map(|d| package_version(&d.join("package.json"))) {
        return Some(v);
    }
    let package = match ai {
        "claude" => Some("@anthropic-ai/claude-code"),
        "chatgpt" => Some("@openai/codex"),
        "opencode" => Some("opencode-ai"),
        _ => None,
    };
    if let (Some(dir), Some(package)) = (program.parent(), package)
        && let Some(v) = package_version(&dir.join("node_modules").join(package).join("package.json"))
    {
        return Some(v);
    }
    version_in_path(&real)
}

fn package_version(file: &Path) -> Option<String> {
    let v: Value = store_util::read_json_or_default(file);
    v["name"].as_str()?;
    v["version"].as_str().map(str::to_string)
}

/// The last folder or file name on the path that is a version ("2.1.40", "v0.20.0", "2025.11.25-d5b3271").
fn version_in_path(path: &Path) -> Option<String> {
    static V: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^v?(\d+\.\d+(?:\.\d+)*(?:[-+][0-9A-Za-z.\-]+)?)$").unwrap());
    path.components().rev().find_map(|c| V.captures(&c.as_os_str().to_string_lossy()).map(|m| m[1].to_string()))
}

// ------------------------------------------------------------------ cleaning

/// The report's text with nothing private left in it.
pub fn clean(text: &str) -> String {
    let home = paths::home_dir();
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .ok()
        .filter(|u| !u.trim().is_empty())
        .or_else(|| home.file_name().and_then(|n| n.to_str()).map(str::to_string))
        .unwrap_or_default();
    crate::compact::known_secrets().into_iter().fold(clean_with(text, &home.to_string_lossy(), &user), |acc, secret| {
        if acc.contains(&secret) { acc.replace(&secret, "[secret]") } else { acc }
    })
}

/// Rules applied in order: a found secret is replaced by its kind in brackets, and a home folder by "~".
static RULES: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        // anyone's home folder: /Users/name, /home/name, C:\Users\name (either slash)
        (r"(?i)(?:\b[a-z]:)?[\\/](?:users|home)[\\/][^\\/\s:;,'`\x22)\]]+", "~"),
        // URL credentials: https://user:pass@host
        (r"(https?://)[^/\s:@]+:[^/\s@]+@", "${1}[secret]@"),
        // keys and tokens by their look: Anthropic and OpenAI (sk-), Stripe (sk_live_), AWS (AKIA), Google (AIza, ya29.), GitHub, Slack, Roblox cookies, PEM, JWTs
        (r"\b(?:sk|rk|pk)[-_](?:live|test)_[A-Za-z0-9]{16,}", "[secret]"),
        (r"\b(?:sk|rk|pk)-[A-Za-z0-9_\-]{12,}", "[secret]"),
        (r"\bAKIA[0-9A-Z]{16}\b", "[secret]"),
        (r"\bAIza[0-9A-Za-z_\-]{20,}", "[secret]"),
        (r"\bya29\.[0-9A-Za-z_\-]{10,}", "[secret]"),
        (r"\b(?:gh[pousr]|github_pat)_[A-Za-z0-9_]{16,}", "[secret]"),
        (r"\bxox[abposr]-[A-Za-z0-9\-]{10,}", "[secret]"),
        (r"_\|WARNING:-DO-NOT-SHARE-THIS[^\s\x22']+", "[secret]"),
        (r"-----BEGIN [A-Z0-9 ]+-----", "[secret]"),
        (r"\beyJ[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}", "[secret]"),
        // a header's credential: "Bearer abc...", "Basic abc..."
        (r"(?i)\b(bearer|basic)\s+[A-Za-z0-9._~+/=\-]{8,}", "$1 [secret]"),
        // a named value: token=..., "api_key": "...", password: ..., Cookie: ...
        (r#"(?i)([A-Za-z0-9_\-]*(?:token|secret|passw(?:or)?d|api[_\-]?key|apikey|cookie|credential|private[_\-]?key)[A-Za-z0-9_\-]*["']?\s*[:=]\s*["']?)[^\s"'&,;]+"#, "${1}[secret]"),
        // in an address: ?t=..., &code=..., &key=...
        (r"(?i)([?&](?:t|token|key|code|access_token|auth|sig|signature)=)[^&\s#]+", "${1}[secret]"),
        (r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9\-]+(?:\.[A-Za-z0-9\-]+)*\.[A-Za-z]{2,}", "[email]"),
    ]
    .into_iter()
    .map(|(re, to)| (Regex::new(re).unwrap(), to))
    .collect()
});

/// Compiled this-machine scrub patterns, keyed by source: a report runs the same home folder and login name
/// every time, so each pattern is compiled once and reused.
fn scrub_regex(pattern: &str) -> Option<Regex> {
    const MAX: usize = 32;
    static CACHE: LazyLock<Mutex<HashMap<String, Option<Regex>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(re) = cache.get(pattern) {
        return re.clone();
    }
    if cache.len() >= MAX {
        cache.clear();
    }
    let re = Regex::new(pattern).ok();
    cache.insert(pattern.to_string(), re.clone());
    re
}

fn clean_with(text: &str, home: &str, user: &str) -> String {
    let mut s = text.to_string();
    // this computer's own home folder first, whatever its name, written with either slash
    let home = home.trim_end_matches(['/', '\\']);
    if home.len() > 1 {
        for h in [home.to_string(), home.replace('\\', "/"), home.replace('/', "\\")] {
            let pattern = format!("(?i){}", regex::escape(&h));
            s = scrub_regex(&pattern).map(|re| re.replace_all(&s, "~").into_owned()).unwrap_or(s);
        }
    }
    for (re, to) in RULES.iter() {
        s = re.replace_all(&s, *to).into_owned();
    }
    // anything long and opaque that is left (a key with no name beside it): 32+ base64/hex/token chars including '/'
    // for AWS/OAuth secrets, while preserving normal slash-separated filesystem paths.
    static OPAQUE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z0-9_+\-/]{32,}={0,2}").unwrap());
    s = OPAQUE.replace_all(&s, |c: &regex::Captures| {
        let tok = &c[0];
        let is_path = tok.starts_with('/') || (tok.contains('/') && tok.contains('.') && tok.matches('/').count() >= 3);
        if tok.chars().any(|ch| ch.is_ascii_digit()) && tok.chars().any(|ch| ch.is_ascii_alphabetic()) && !is_path { "[secret]" } else { tok }.to_string()
    }).into_owned();
    if user.chars().count() >= 3 && let Some(re) = scrub_regex(&format!(r"(?i)\b{}\b", regex::escape(user))) {
        s = re.replace_all(&s, "[user]").into_owned();
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_keeps_no_secret_email_home_or_name() {
        let home = "/Users/robin";
        let cases = [
            ("Could not read /Users/robin/Documents/game/a.lua", "Could not read ~/Documents/game/a.lua"),
            (r"Could not open C:\Users\Sam\AppData\x.json", r"Could not open ~\AppData\x.json"),
            ("Could not open C:/Users/someone/x and /home/pat/y", "Could not open ~/x and ~/y"),
            ("Signed in as robin.l@example.co.uk, then pat@mail.org", "Signed in as [email], then [email]"),
            ("key sk-ant-api03-AbCdEf123456_xyz was refused", "key [secret] was refused"),
            ("Google said AIzaSyA1b2C3d4E5f6G7h8I9j0KlMnOpQrStU bad", "Google said [secret] bad"),
            ("push failed with ghp_abcdefghijklmnopqrstuvwxyz0123", "push failed with [secret]"),
            ("Authorization: Bearer abc.def-ghi_jkl", "Authorization: Bearer [secret]"),
            (r#"{"api_key": "plain-words-key", "token":"x1"}"#, r#"{"api_key": "[secret]", "token":"[secret]"}"#),
            ("GEMINI_API_KEY=hunter22 password: swordfish", "GEMINI_API_KEY=[secret] password: [secret]"),
            ("opened http://127.0.0.1:4100/?t=abcdef&x=1", "opened http://127.0.0.1:4100/?t=[secret]&x=1"),
            ("jwt eyJhbGciOiJIUzI1.eyJzdWIiOiIxMjM0.SflKxwRJSMeKKF2QT4", "jwt [secret]"),
            ("a hex 0123456789abcdef0123456789abcdef01 left", "a hex [secret] left"),
            ("aws AKIAIOSFODNN7EXAMPLE and secret wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY", "aws [secret] and secret [secret]"),
            ("https://alice:s3cr!t@git.example.com/repo", "https://[secret]@git.example.com/repo"),
            ("cookie _|WARNING:-DO-NOT-SHARE-THIS.abc123def456", "cookie [secret]"),
            ("robin's laptop went to sleep", "[user]'s laptop went to sleep"),
        ];
        for (from, to) in cases {
            assert_eq!(clean_with(from, home, "robin"), to, "{from}");
        }
        let stripe_case = format!("stripe {}_{}_{} and https://alice:s3cr!t@git.example.com/repo", "sk", "live", "51AbCdEfGhIjKlMnOpQrStUvWx");
        assert_eq!(clean_with(&stripe_case, home, "robin"), "stripe [secret] and https://[secret]@git.example.com/repo");
        // plain words, versions and short names stay as they were
        let plain = "Claude Code: found, version 2.1.40, signed in. A_very_long_function_name_without_digits_in_it stays.";
        assert_eq!(clean_with(plain, home, "robin"), plain);
        // a Windows home folder given with backslashes is found written either way
        assert_eq!(clean_with(r"C:/Users/Ro Bin/x and C:\Users\Ro Bin\y", r"C:\Users\Ro Bin", ""), r"~/x and ~\y");
    }

    #[test]
    fn a_programs_version_comes_from_its_own_files() {
        assert_eq!(version_in_path(Path::new("/u/.local/share/claude/versions/2.1.40")).as_deref(), Some("2.1.40"));
        assert_eq!(version_in_path(Path::new("/opt/homebrew/Cellar/opencode/v0.20.0/bin/opencode")).as_deref(), Some("0.20.0"));
        assert_eq!(version_in_path(Path::new("/u/.local/share/cursor-agent/versions/2025.11.25-d5b3271/cursor-agent")).as_deref(), Some("2025.11.25-d5b3271"));
        assert_eq!(version_in_path(Path::new("/usr/local/bin/agy")), None);
        // an npm package: its package.json above the real file wins over a version in the path (node's own)
        let dir = paths::test_dir("diag-version");
        let _ = fs::remove_dir_all(&dir);
        let pkg = dir.join("v22.1.0").join("lib").join("node_modules").join("@anthropic-ai").join("claude-code");
        fs::create_dir_all(&pkg).unwrap();
        fs::write(pkg.join("package.json"), r#"{"name": "@anthropic-ai/claude-code", "version": "2.0.9"}"#).unwrap();
        fs::write(pkg.join("cli.js"), "").unwrap();
        assert_eq!(version_of("claude", &pkg.join("cli.js")).as_deref(), Some("2.0.9"));
        // an npm shim: the package in node_modules beside it
        let bin = dir.join("npm");
        let beside = bin.join("node_modules").join("opencode-ai");
        fs::create_dir_all(&beside).unwrap();
        fs::write(beside.join("package.json"), r#"{"name": "opencode-ai", "version": "1.4.0"}"#).unwrap();
        fs::write(bin.join("opencode.cmd"), "").unwrap();
        assert_eq!(version_of("opencode", &bin.join("opencode.cmd")).as_deref(), Some("1.4.0"));
        let _ = fs::remove_dir_all(&dir);
    }
}
