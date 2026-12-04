//! Local web UI support for the headless Linux server (`fridae-headless`, built without the `window` feature).
//!
//! Desktop builds (macOS, Windows, and Linux with `window`) never activate this module at runtime; keeping the logic
//! platform-agnostic lets every security check, cookie parser, rate limiter, and HTTP flow run in `cargo test` on any OS.
//!
//! Security model:
//! - Default bind is loopback `127.0.0.1:47528` (`--web-host` / `FRIDAE_WEB_HOST`, `--web-port` / `FRIDAE_WEB_PORT`,
//!   `--web-allowed-hosts` / `FRIDAE_WEB_ALLOWED_HOSTS`, `--no-web` / `--web` / `FRIDAE_NO_WEB=1`).
//! - 256-bit access token (`rc::random_hex(32)`) + per-login 256-bit HttpOnly SameSite=Strict session cookies
//!   (`fridae_web_session`) tracked server-side so `POST /api/web-signout` revokes sessions immediately.
//! - Visiting `/?t=<token>` sets the session cookie and 302-redirects to `/` so the token leaves the URL bar/history.
//! - Cookie-authenticated mutating requests (`POST`) must carry `X-Fridae-Web: 1` (blocking cross-origin simple forms)
//!   and pass `Origin` == `Host` validation when `Origin` is present.
//! - Failed auth attempts are atomically rate-limited per client peer (IPv4 or IPv6 `/64`, 10 failures / 60s -> 429)
//!   across `/api/web-auth`, `GET /?t=...`, and failed `X-Token` probes.
//! - `/mcp` is strictly isolated on a dedicated internal `127.0.0.1:0` listener and NEVER served on the web listener.

use std::{
    collections::{HashMap, VecDeque},
    fs,
    net::{IpAddr, Ipv6Addr},
    path::Path,
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::remote_common as rc;

/// True only in the headless Linux server build (never macOS, Windows, or desktop GUI builds).
pub const ENABLED_ON_THIS_BUILD: bool = cfg!(all(target_os = "linux", not(feature = "window")));

pub const COOKIE_NAME: &str = "fridae_web_session";
const WEB_REQUEST: &str = "web-request";
const WEB_ANSWER: &str = "web-answer";
const MAX_AUTH_FAILS: usize = 10;
const AUTH_WINDOW: Duration = Duration::from_secs(60);
const MAX_TRACKED_IPS: usize = 512;
const MAX_SESSIONS: usize = 64;

/// Parsed web-server options for `fridae-headless`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebConfig {
    pub enabled: bool,
    pub host: IpAddr,
    /// `None` = try default `PAGE_PORT` (47528) and fall back to `:0`; `Some(p)` = require port `p`.
    pub port: Option<u16>,
    /// Extra allowed `Host` names (lowercased, without port), e.g. for a local TLS reverse proxy.
    pub allowed_hosts: Vec<String>,
}

impl Default for WebConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            host: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            port: None,
            allowed_hosts: Vec::new(),
        }
    }
}

fn parse_allowed_hosts(raw: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for part in raw.split(',') {
        let h = part.trim().to_ascii_lowercase();
        if h.is_empty() {
            continue;
        }
        if parse_host_header(&h).is_none() || h.contains(':') {
            return Err(format!("Invalid allowed host `{part}` (expected hostname without port or scheme)."));
        }
        if !out.contains(&h) {
            out.push(h);
        }
    }
    Ok(out)
}

/// Parse `--no-web`, `--web`, `--web-host <ip>`, `--web-port <port>`, `--web-allowed-hosts <csv>` from CLI args,
/// with `FRIDAE_NO_WEB`, `FRIDAE_WEB_HOST`, `FRIDAE_WEB_PORT`, and `FRIDAE_WEB_ALLOWED_HOSTS` environment fallbacks
/// (CLI flags win over environment variables and suppress validation of overridden env values).
pub fn parse_config(args: &[String], env_get: impl Fn(&str) -> Option<String>) -> Result<WebConfig, String> {
    let mut cli_enabled: Option<bool> = None;
    let mut cli_host: Option<String> = None;
    let mut cli_port: Option<String> = None;
    let mut cli_allowed_hosts: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--no-web" {
            cli_enabled = Some(false);
        } else if a == "--web" {
            cli_enabled = Some(true);
        } else if let Some(val) = a.strip_prefix("--web-host=") {
            cli_host = Some(val.to_string());
        } else if a == "--web-host" {
            i += 1;
            let val = args.get(i).ok_or("--web-host requires an IP address (for example 127.0.0.1 or 0.0.0.0).")?;
            cli_host = Some(val.clone());
        } else if let Some(val) = a.strip_prefix("--web-port=") {
            cli_port = Some(val.to_string());
        } else if a == "--web-port" {
            i += 1;
            let val = args.get(i).ok_or("--web-port requires a port number (1..65535).")?;
            cli_port = Some(val.clone());
        } else if let Some(val) = a.strip_prefix("--web-allowed-hosts=") {
            cli_allowed_hosts = Some(val.to_string());
        } else if a == "--web-allowed-hosts" {
            i += 1;
            let val = args.get(i).ok_or("--web-allowed-hosts requires a comma-separated list of hostnames.")?;
            cli_allowed_hosts = Some(val.clone());
        }
        i += 1;
    }

    let enabled = match cli_enabled {
        Some(v) => v,
        None => match env_get("FRIDAE_NO_WEB") {
            Some(v) => !matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"),
            None => true,
        },
    };
    let mut cfg = WebConfig { enabled, ..Default::default() };

    if let Some(val) = cli_host {
        let t = val.trim();
        cfg.host = t.parse::<IpAddr>().map_err(|_| format!("Invalid --web-host `{val}` (expected an IP address such as 127.0.0.1 or 0.0.0.0)."))?;
    } else if let Some(v) = env_get("FRIDAE_WEB_HOST") {
        let t = v.trim();
        if !t.is_empty() {
            cfg.host = t.parse::<IpAddr>().map_err(|_| format!("Invalid FRIDAE_WEB_HOST `{t}` (expected an IP address such as 127.0.0.1 or 0.0.0.0)."))?;
        }
    }

    if let Some(val) = cli_port {
        let t = val.trim();
        let p = t.parse::<u16>().ok().filter(|&p| p > 0).ok_or_else(|| format!("Invalid --web-port `{val}` (expected 1..65535)."))?;
        cfg.port = Some(p);
    } else if let Some(v) = env_get("FRIDAE_WEB_PORT") {
        let t = v.trim();
        if !t.is_empty() {
            let p = t.parse::<u16>().ok().filter(|&p| p > 0).ok_or_else(|| format!("Invalid FRIDAE_WEB_PORT `{t}` (expected 1..65535)."))?;
            cfg.port = Some(p);
        }
    }

    if let Some(val) = cli_allowed_hosts {
        cfg.allowed_hosts = parse_allowed_hosts(&val)?;
    } else if let Some(v) = env_get("FRIDAE_WEB_ALLOWED_HOSTS") {
        cfg.allowed_hosts = parse_allowed_hosts(&v)?;
    }

    Ok(cfg)
}

fn ct_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// Group peer IPs for rate limiting: IPv4 exact address, IPv6 `/64` prefix (prevents `/64` address rotation resets).
pub fn peer_rate_key(ip: Option<IpAddr>) -> String {
    match ip {
        Some(IpAddr::V4(v4)) => v4.to_string(),
        Some(IpAddr::V6(v6)) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                v4.to_string()
            } else {
                let s = v6.segments();
                format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
            }
        }
        None => "unknown".into(),
    }
}

/// Live runtime state shared by the headless Linux web UI server.
pub struct WebState {
    pub bind_host: IpAddr,
    pub port: u16,
    pub access_token: String,
    pub allowed_hosts: Vec<String>,
    local_addrs: Vec<String>,
    host_name: String,
    sessions: Mutex<VecDeque<String>>,
    fails: Mutex<HashMap<String, VecDeque<Instant>>>,
}

impl WebState {
    pub fn new(bind_host: IpAddr, port: u16, access_token: String, allowed_hosts: Vec<String>) -> Self {
        let local_addrs = if bind_host.is_unspecified() {
            crate::headless::addresses()
        } else {
            Vec::new()
        };
        let host_name = rc::identity()["name"]
            .as_str()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        Self {
            bind_host,
            port,
            access_token,
            allowed_hosts,
            local_addrs,
            host_name,
            sessions: Mutex::new(VecDeque::new()),
            fails: Mutex::new(HashMap::new()),
        }
    }

    pub fn base_url(&self, host_override: Option<&str>) -> String {
        let host = host_override.map(str::to_string).unwrap_or_else(|| format_host_for_url(self.bind_host));
        format!("http://{host}:{}/", self.port)
    }

    pub fn login_url(&self, host_override: Option<&str>) -> String {
        format!("{}?t={}", self.base_url(host_override), self.access_token)
    }

    /// Issue a fresh 256-bit server-tracked session token (evicting oldest if `MAX_SESSIONS` reached).
    pub fn issue_session(&self) -> String {
        let id = rc::random_hex(32);
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        while sessions.len() >= MAX_SESSIONS {
            sessions.pop_front();
        }
        sessions.push_back(id.clone());
        id
    }

    /// Constant-time check against active server-side session tokens.
    pub fn valid_session(&self, candidate: &str) -> bool {
        if candidate.is_empty() {
            return false;
        }
        let sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let mut matched = false;
        for s in sessions.iter() {
            if ct_eq(candidate, s) {
                matched = true;
            }
        }
        matched
    }

    /// Revoke the presented session token (or all sessions if `candidate` is `None`).
    pub fn revoke_session(&self, candidate: Option<&str>) {
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        match candidate {
            Some(tok) if !tok.is_empty() => sessions.retain(|s| !ct_eq(tok, s)),
            _ => sessions.clear(),
        }
    }

    /// Validate HTTP `Host` header against bind address, local addresses/hostname (on `0.0.0.0`/`::`), and `--web-allowed-hosts`.
    pub fn host_allowed(&self, host_header: &str) -> bool {
        host_allowed_for(host_header, self.bind_host, &self.local_addrs, &self.host_name, &self.allowed_hosts)
    }

    /// Returns `true` if this peer key is currently rate-limited for failed auth attempts.
    pub fn is_rate_limited(&self, peer_key: &str) -> bool {
        let mut map = self.fails.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let Some(q) = map.get_mut(peer_key) else { return false };
        while q.front().is_some_and(|t| now.duration_since(*t) > AUTH_WINDOW) {
            q.pop_front();
        }
        q.len() >= MAX_AUTH_FAILS
    }

    /// Atomically check whether `peer_key` is already rate-limited, and record this failed attempt under the same lock.
    /// Returns `true` if the peer has reached or exceeded the limit (`429`).
    pub fn check_and_record_failure(&self, peer_key: &str) -> bool {
        let mut map = self.fails.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if map.len() >= MAX_TRACKED_IPS && !map.contains_key(peer_key) {
            map.retain(|_, q| q.back().is_some_and(|t| now.duration_since(*t) <= AUTH_WINDOW));
            if map.len() >= MAX_TRACKED_IPS
                && let Some(oldest_key) = map
                    .iter()
                    .min_by_key(|(_, q)| q.back().copied())
                    .map(|(k, _)| k.clone())
            {
                map.remove(&oldest_key);
            }
        }
        let q = map.entry(peer_key.to_string()).or_default();
        while q.front().is_some_and(|t| now.duration_since(*t) > AUTH_WINDOW) {
            q.pop_front();
        }
        if q.len() >= MAX_AUTH_FAILS {
            return true;
        }
        q.push_back(now);
        false
    }

    /// Clear rate-limit history for `peer_key` after a valid sign-in.
    pub fn clear_failures(&self, peer_key: &str) {
        self.fails.lock().unwrap_or_else(|e| e.into_inner()).remove(peer_key);
    }

    pub fn set_session_cookie(session_id: &str, secure: bool) -> String {
        let sec = if secure { "; Secure" } else { "" };
        format!("{COOKIE_NAME}={session_id}; HttpOnly; SameSite=Strict; Path=/{sec}")
    }

    pub fn clear_session_cookie(secure: bool) -> String {
        let sec = if secure { "; Secure" } else { "" };
        format!("{COOKIE_NAME}=; Max-Age=0; HttpOnly; SameSite=Strict; Path=/{sec}")
    }
}

pub fn format_host_for_url(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(v4) if v4.is_unspecified() => "127.0.0.1".into(),
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) if v6.is_unspecified() => "[::1]".into(),
        IpAddr::V6(v6) => format!("[{v6}]"),
    }
}

/// Extract a named cookie value from an HTTP `Cookie` header.
pub fn cookie_value(cookie_header: &str, name: &str) -> Option<String> {
    for part in cookie_header.split(';') {
        let trimmed = part.trim();
        if let Some((k, v)) = trimmed.split_once('=')
            && k.trim() == name
        {
            let val = v.trim();
            if !val.is_empty() {
                return Some(val.to_string());
            }
        }
    }
    None
}

/// Strictly parse an HTTP `Host` header into its bare host (without port or IPv6 brackets), validating any optional `:port`.
pub fn parse_host_header(host_header: &str) -> Option<&str> {
    let raw = host_header.trim();
    if raw.is_empty() || raw.bytes().any(|b| b <= 0x20 || matches!(b, b'/' | b'\\' | b'@' | b'?' | b'#')) {
        return None;
    }
    if let Some(rest) = raw.strip_prefix('[') {
        let (ip_str, after) = rest.split_once(']')?;
        ip_str.parse::<Ipv6Addr>().ok()?;
        if after.is_empty() {
            return Some(ip_str);
        }
        let port_str = after.strip_prefix(':')?;
        port_str.parse::<u16>().ok().filter(|&p| p > 0)?;
        return Some(ip_str);
    }
    if let Some((host, port_str)) = raw.split_once(':') {
        if host.is_empty() || port_str.contains(':') {
            return None;
        }
        port_str.parse::<u16>().ok().filter(|&p| p > 0)?;
        return Some(host);
    }
    Some(raw)
}

/// Validate the HTTP `Host` header against the bind address, local interface IPs / hostname (when bound to `0.0.0.0`/`::`),
/// and any explicit `--web-allowed-hosts` entries to prevent DNS rebinding.
pub fn host_allowed_for(
    host_header: &str,
    bind_host: IpAddr,
    local_addrs: &[String],
    host_name: &str,
    allowed_hosts: &[String],
) -> bool {
    let Some(host) = parse_host_header(host_header) else {
        return false;
    };
    let is_loopback_name = host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1";
    if is_loopback_name {
        return true;
    }
    if allowed_hosts.iter().any(|h| h.eq_ignore_ascii_case(host)) {
        return true;
    }
    if bind_host.is_loopback() {
        return false;
    }
    if bind_host.is_unspecified() {
        if local_addrs.iter().any(|a| a.eq_ignore_ascii_case(host)) {
            return true;
        }
        if !host_name.is_empty()
            && (host.eq_ignore_ascii_case(host_name)
                || host.eq_ignore_ascii_case(&format!("{host_name}.local")))
        {
            return true;
        }
        return false;
    }
    host == bind_host.to_string()
}

/// Anti-CSRF check for cookie-authenticated mutating (`POST`) requests:
/// requires `X-Fridae-Web: 1` (cannot be sent by cross-origin HTML forms) and, if `Origin` is present, its authority
/// must match the `Host` header.
pub fn csrf_ok(x_fridae_web: &str, origin_header: &str, host_header: &str) -> bool {
    if x_fridae_web.trim() != "1" {
        return false;
    }
    let orig = origin_header.trim();
    if orig.is_empty() {
        return true;
    }
    let Some(rest) = orig.strip_prefix("http://").or_else(|| orig.strip_prefix("https://")) else {
        return false;
    };
    let orig_authority = rest.split('/').next().unwrap_or("");
    orig_authority.eq_ignore_ascii_case(host_header.trim())
}

/// Print-friendly startup banner lines for the headless Linux web UI.
pub fn banner_lines(bind_host: IpAddr, port: u16, addresses: &[String], access_token: &str) -> String {
    let mut out = String::new();
    if bind_host.is_loopback() {
        let host = format_host_for_url(bind_host);
        out.push_str(&format!("  Local web UI: http://{host}:{port}/\n"));
        out.push_str(&format!("  Sign-in link: http://{host}:{port}/?t={access_token}\n"));
        out.push_str(&format!("  SSH tunnel:   ssh -L {port}:127.0.0.1:{port} <user>@<server>\n"));
    } else if bind_host.is_unspecified() {
        let mut urls: Vec<String> = addresses.iter().map(|a| format!("http://{a}:{port}/")).collect();
        if urls.is_empty() {
            urls.push(format!("http://127.0.0.1:{port}/"));
        }
        out.push_str(&format!("  Local web UI: {}\n", urls.join(", ")));
        let first = addresses.first().map(String::as_str).unwrap_or("127.0.0.1");
        out.push_str(&format!("  Sign-in link: http://{first}:{port}/?t={access_token}\n"));
        out.push_str("  Note: HTTP is unencrypted on LAN — use SSH tunneling, Tailscale, or a local TLS proxy.\n");
    } else {
        let host = format_host_for_url(bind_host);
        out.push_str(&format!("  Local web UI: http://{host}:{port}/\n"));
        out.push_str(&format!("  Sign-in link: http://{host}:{port}/?t={access_token}\n"));
        out.push_str("  Note: HTTP is unencrypted on LAN — use SSH tunneling, Tailscale, or a local TLS proxy.\n");
    }
    out.push_str("  Print the web UI link anytime: fridae-headless --web-url\n");
    out
}

/// `--web-url`: ask the running headless copy for its active web UI URL & sign-in link via private 0600 files.
pub fn ask_web_url(lock_dir: &Path, dir: &Path, wait: Duration) -> Result<Value, String> {
    if !crate::headless::Lock::held(lock_dir) {
        return Err(crate::headless::NOT_RUNNING.into());
    }
    let nonce = rc::random_hex(8);
    let _ = fs::remove_file(dir.join(WEB_ANSWER));
    rc::write_private(&dir.join(WEB_REQUEST), nonce.as_bytes()).map_err(|e| e.to_string())?;
    let start = Instant::now();
    while start.elapsed() < wait {
        if let Ok(text) = fs::read_to_string(dir.join(WEB_ANSWER))
            && let Ok(v) = serde_json::from_str::<Value>(&text)
            && v["nonce"] == nonce.as_str()
        {
            let _ = fs::remove_file(dir.join(WEB_ANSWER));
            return match v["error"].as_str() {
                Some(e) => Err(e.to_string()),
                None => Ok(v),
            };
        }
        thread::sleep(Duration::from_millis(100));
    }
    let _ = fs::remove_file(dir.join(WEB_REQUEST));
    Err(crate::headless::NOT_RUNNING.into())
}

/// Running copy's side: answer a `--web-url` request waiting in `dir`.
pub fn answer_web_request(dir: &Path, describe: impl Fn() -> Result<Value, String>) -> bool {
    let req_path = dir.join(WEB_REQUEST);
    let Ok(raw) = fs::read_to_string(&req_path) else { return false };
    let _ = fs::remove_file(&req_path);
    let nonce = raw.trim();
    if nonce.is_empty() {
        return false;
    }
    let mut payload = match describe() {
        Ok(Value::Object(m)) => Value::Object(m),
        Ok(_) => json!({}),
        Err(e) => json!({"error": e}),
    };
    if let Value::Object(m) = &mut payload {
        m.insert("nonce".into(), json!(nonce));
    }
    let _ = rc::write_private(&dir.join(WEB_ANSWER), payload.to_string().as_bytes());
    true
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Self-contained Fridae-styled sign-in gate HTML served to unauthenticated browsers on the headless Linux web UI.
pub fn login_page_html(host_name: &str, version: &str, error_msg: Option<&str>) -> String {
    let name_html = escape_html(host_name);
    let ver_html = escape_html(version);
    let err_html = match error_msg {
        Some(e) if !e.is_empty() => format!(r#"<p id="err" class="err" role="alert">{}</p>"#, escape_html(e)),
        _ => r#"<p id="err" class="err" role="alert" hidden></p>"#.into(),
    };
    format!(
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<link rel="icon" type="image/png" href="/logo.png">
<title>Fridae · Sign in ({name_html})</title>
<style>
:root {{
  --bg: #0c0c0e; --panel: #141418; --card: #19191f; --text: #f4f4f5; --dim: #a1a1aa;
  --faint: #71717a; --line: rgba(255,255,255,0.09); --line-strong: rgba(255,255,255,0.16);
  --accent: #f4f4f5; --ink: #0c0c0e; --bad: #ff6467; --bad-bg: rgba(229,72,77,0.14);
  --r-s: 8px; --r-m: 12px; --r-l: 16px;
}}
@media (prefers-color-scheme: light) {{
  :root {{
    --bg: #fafafa; --panel: #f4f4f5; --card: #ffffff; --text: #18181b; --dim: #52525b;
    --faint: #71717a; --line: rgba(0,0,0,0.09); --line-strong: rgba(0,0,0,0.16);
    --accent: #18181b; --ink: #fafafa; --bad: #dc2626; --bad-bg: rgba(220,38,38,0.10);
  }}
}}
* {{ box-sizing: border-box; }}
html, body {{ height: 100%; margin: 0; background: var(--bg); color: var(--text);
  font: 14px/1.55 "Geist", -apple-system, BlinkMacSystemFont, "Segoe UI", system-ui, sans-serif;
  -webkit-font-smoothing: antialiased; }}
body {{ display: grid; place-items: center; padding: 24px; }}
main {{ width: min(420px, 100%); padding: 28px; border-radius: var(--r-l);
  background: var(--card); border: 1px solid var(--line-strong);
  box-shadow: 0 24px 64px rgba(0,0,0,0.28); }}
.brand {{ display: flex; align-items: center; gap: 10px; margin-bottom: 18px; }}
.brand img {{ width: 24px; height: 24px; display: block; }}
@media (prefers-color-scheme: light) {{ .brand img {{ filter: invert(1); }} }}
.brand strong {{ font-size: 15px; font-weight: 600; letter-spacing: -0.01em; }}
.badge {{ margin-left: auto; padding: 2px 8px; border-radius: var(--r-s);
  border: 1px solid var(--line); font-size: 11px; color: var(--dim); }}
h1 {{ margin: 0 0 6px; font-size: 19px; line-height: 1.3; font-weight: 600; letter-spacing: -0.015em; }}
.sub {{ margin: 0 0 18px; color: var(--dim); font-size: 13px; }}
label {{ display: block; margin-bottom: 6px; font-size: 12px; font-weight: 500; color: var(--dim); }}
input {{ width: 100%; height: 38px; padding: 0 12px; border-radius: var(--r-s);
  border: 1px solid var(--line-strong); background: var(--panel); color: var(--text);
  font: 13px ui-monospace, SFMono-Regular, Menlo, monospace; outline: none; }}
input:focus {{ border-color: var(--accent); }}
button {{ width: 100%; height: 38px; margin-top: 12px; border: 0; border-radius: var(--r-s);
  background: var(--accent); color: var(--ink); font: 500 13px/1 inherit; cursor: pointer; }}
button:disabled {{ opacity: 0.55; cursor: default; }}
.err {{ margin: 12px 0 0; padding: 8px 10px; border-radius: var(--r-s);
  background: var(--bad-bg); color: var(--bad); font-size: 12.5px; }}
.err[hidden] {{ display: none; }}
.hint {{ margin: 18px 0 0; padding-top: 14px; border-top: 1px solid var(--line);
  color: var(--faint); font-size: 12px; line-height: 1.5; }}
code {{ padding: 1px 5px; border-radius: 4px; background: var(--panel);
  border: 1px solid var(--line); color: var(--dim); font-size: 11.5px; white-space: nowrap; }}
</style>
</head>
<body>
<main>
  <div class="brand">
    <img src="/logo.png" alt="">
    <strong>Fridae</strong>
    <span class="badge">{name_html} · v{ver_html}</span>
  </div>
  <h1>Sign in to this server</h1>
  <p class="sub">Enter the access token printed by <code>fridae-headless</code> to open the full web interface.</p>
  <form id="f">
    <label for="tok">Access token</label>
    <input id="tok" name="token" type="password" autocomplete="current-password" placeholder="Paste access token…" required autofocus>
    <button id="go" type="submit">Unlock web UI</button>
    {err_html}
  </form>
  <p class="hint">Need the link or token again? Run <code>fridae-headless --web-url</code> on <strong>{name_html}</strong>.</p>
</main>
<script>
const f = document.getElementById("f"), tok = document.getElementById("tok"), go = document.getElementById("go"), err = document.getElementById("err");
f.addEventListener("submit", async (e) => {{
  e.preventDefault();
  const v = tok.value.trim();
  if (!v) return;
  go.disabled = true; err.hidden = true;
  try {{
    const r = await fetch("/api/web-auth", {{
      method: "POST",
      headers: {{ "Content-Type": "application/json", "X-Fridae-Web": "1" }},
      body: JSON.stringify({{ token: v }})
    }});
    const j = await r.json().catch(() => ({{}}));
    if (r.ok && j.ok) {{ location.replace("/"); return; }}
    err.textContent = j.error || (r.status === 429 ? "Too many attempts. Wait a minute and try again." : "That token did not match.");
    err.hidden = false; tok.select();
  }} catch {{
    err.textContent = "Could not reach the Fridae server.";
    err.hidden = false;
  }} finally {{
    go.disabled = false;
  }}
}});
</script>
</body>
</html>"##
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn parse_config_defaults_env_and_cli_precedence() {
        let empty = |_: &str| None;
        let d = parse_config(&[], empty).unwrap();
        assert_eq!(d, WebConfig { enabled: true, host: IpAddr::V4(Ipv4Addr::LOCALHOST), port: None, allowed_hosts: vec![] });

        let env = |k: &str| match k {
            "FRIDAE_WEB_HOST" => Some("0.0.0.0".into()),
            "FRIDAE_WEB_PORT" => Some("8080".into()),
            "FRIDAE_WEB_ALLOWED_HOSTS" => Some("fridae.example.com, dev.tail.ts.net".into()),
            _ => None,
        };
        let from_env = parse_config(&[], env).unwrap();
        assert_eq!(from_env.host, IpAddr::V4(Ipv4Addr::UNSPECIFIED));
        assert_eq!(from_env.port, Some(8080));
        assert_eq!(from_env.allowed_hosts, vec!["fridae.example.com", "dev.tail.ts.net"]);

        // CLI overrides env (even if env has bad value)
        let bad_env = |k: &str| match k {
            "FRIDAE_NO_WEB" => Some("1".into()),
            "FRIDAE_WEB_HOST" => Some("bad-host".into()),
            "FRIDAE_WEB_PORT" => Some("bad-port".into()),
            _ => None,
        };
        let args: Vec<String> = ["--web", "--web-host", "127.0.0.1", "--web-port=9001", "--web-allowed-hosts=app.local"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let over = parse_config(&args, bad_env).unwrap();
        assert!(over.enabled);
        assert_eq!(over.host, IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert_eq!(over.port, Some(9001));
        assert_eq!(over.allowed_hosts, vec!["app.local"]);

        // --no-web disables web UI
        let off = parse_config(&["--no-web".into()], empty).unwrap();
        assert!(!off.enabled);

        // Invalid values rejected
        assert!(parse_config(&["--web-host".into(), "not-an-ip".into()], empty).is_err());
        assert!(parse_config(&["--web-port".into(), "0".into()], empty).is_err());
        assert!(parse_config(&["--web-port".into(), "abc".into()], empty).is_err());
        assert!(parse_config(&["--web-allowed-hosts".into(), "bad/host".into()], empty).is_err());
    }

    #[test]
    fn cookie_host_csrf_sessions_and_rate_limit_enforced() {
        assert_eq!(cookie_value("a=1; fridae_web_session=abc123; b=2", COOKIE_NAME).as_deref(), Some("abc123"));
        assert_eq!(cookie_value("other=1", COOKIE_NAME), None);

        // Strict Host header parsing rejects malformed ports/garbage
        assert_eq!(parse_host_header("127.0.0.1:47528"), Some("127.0.0.1"));
        assert_eq!(parse_host_header("[::1]:47528"), Some("::1"));
        assert_eq!(parse_host_header("localhost:foo@evil.com"), None);
        assert_eq!(parse_host_header("[::1]garbage"), None);
        assert_eq!(parse_host_header("localhost:0"), None);

        // Loopback bind rejects external Host headers unless explicitly in allowed_hosts
        let lo = IpAddr::V4(Ipv4Addr::LOCALHOST);
        assert!(host_allowed_for("127.0.0.1:47528", lo, &[], "srv", &[]));
        assert!(host_allowed_for("localhost:47528", lo, &[], "srv", &[]));
        assert!(host_allowed_for("[::1]:47528", lo, &[], "srv", &[]));
        assert!(!host_allowed_for("evil.example:47528", lo, &[], "srv", &[]));
        assert!(host_allowed_for("fridae.example.com", lo, &[], "srv", &["fridae.example.com".into()]));

        // 0.0.0.0 bind allows only loopback, local interface IPs, server hostname, or allowed_hosts — NEVER evil.example
        let unspec = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
        let addrs = vec!["192.168.1.50".to_string()];
        assert!(host_allowed_for("192.168.1.50:47528", unspec, &addrs, "prod-linux", &[]));
        assert!(host_allowed_for("prod-linux.local:47528", unspec, &addrs, "prod-linux", &[]));
        assert!(!host_allowed_for("evil.example:47528", unspec, &addrs, "prod-linux", &[]));

        // Specific LAN bind allows that IP + loopback only
        let lan: IpAddr = "100.64.0.9".parse().unwrap();
        assert!(host_allowed_for("100.64.0.9:47528", lan, &[], "srv", &[]));
        assert!(host_allowed_for("127.0.0.1:47528", lan, &[], "srv", &[]));
        assert!(!host_allowed_for("100.64.0.10:47528", lan, &[], "srv", &[]));

        // IPv6 /64 rate-limit grouping
        let v6a: IpAddr = "2001:db8:abcd:1234::1".parse().unwrap();
        let v6b: IpAddr = "2001:db8:abcd:1234::9999".parse().unwrap();
        assert_eq!(peer_rate_key(Some(v6a)), peer_rate_key(Some(v6b)));

        // Anti-CSRF check requires X-Fridae-Web: 1 and matching Origin when present
        assert!(csrf_ok("1", "http://127.0.0.1:47528", "127.0.0.1:47528"));
        assert!(csrf_ok("1", "", "127.0.0.1:47528"));
        assert!(!csrf_ok("", "http://127.0.0.1:47528", "127.0.0.1:47528"));
        assert!(!csrf_ok("1", "https://evil.example", "127.0.0.1:47528"));

        // Per-login sessions can be revoked server-side
        let st = WebState::new(lo, 47528, "tok".into(), vec![]);
        let s1 = st.issue_session();
        let s2 = st.issue_session();
        assert_eq!(s1.len(), 64); // 256-bit hex
        assert!(st.valid_session(&s1) && st.valid_session(&s2));
        st.revoke_session(Some(&s1));
        assert!(!st.valid_session(&s1) && st.valid_session(&s2));

        // Atomic rate limiting trips after MAX_AUTH_FAILS and resets on clear
        for _ in 0..MAX_AUTH_FAILS {
            assert!(!st.check_and_record_failure("10.0.0.5"));
        }
        assert!(st.check_and_record_failure("10.0.0.5"));
        assert!(st.is_rate_limited("10.0.0.5"));
        assert!(!st.is_rate_limited("10.0.0.6"));
        st.clear_failures("10.0.0.5");
        assert!(!st.is_rate_limited("10.0.0.5"));
    }

    #[test]
    fn login_page_escapes_host_name_and_error() {
        let html = login_page_html("<script>'x'</script>", "1.0.0", Some("<b>bad</b>"));
        assert!(!html.contains("<script>'x'</script>"));
        assert!(html.contains("&lt;script&gt;&#39;x&#39;&lt;/script&gt;"));
        assert!(html.contains("&lt;b&gt;bad&lt;/b&gt;"));
        assert!(html.contains("/api/web-auth"));
    }
}
