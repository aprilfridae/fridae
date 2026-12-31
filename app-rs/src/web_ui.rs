//! Local web UI support for the headless Linux server (`fridae-headless`, built without the `window` feature).
//!
//! Desktop builds (macOS, Windows, and Linux with `window`) never activate this module at runtime; keeping the logic
//! platform-agnostic lets every security check, cookie parser, rate limiter, and HTTP flow run in `cargo test` on any OS.
//!
//! Security model:
//! - Default bind is loopback `127.0.0.1:47528` (`--web-host` / `FRIDAE_WEB_HOST`, `--web-port` / `FRIDAE_WEB_PORT`,
//!   `--web-allowed-hosts` / `FRIDAE_WEB_ALLOWED_HOSTS`, `--no-web` / `--web` / `FRIDAE_NO_WEB=1`).
//! - 256-bit access token (`rc::random_hex(32)`) + per-login 256-bit HttpOnly SameSite=Strict session cookies
//!   (`fridae_web_session`) tracked server-side so `POST /api/web-signout` revokes sessions immediately. Only their
//!   SHA-256 is kept, also on the disk (`web-sessions.json`, 0600, in the private folder), so a browser stays signed in
//!   when the server starts again; one that was not used for 30 days is forgotten.
//! - Two pages, both behind the sign-in: `/console` (the server's own, where `/` leads) and `/chat` (the app).
//! - Visiting `/?t=<token>` sets the session cookie and 302-redirects to `/` so the token leaves the URL bar/history.
//! - Cookie-authenticated mutating requests (`POST`) must carry `X-Fridae-Web: 1` (blocking cross-origin simple forms)
//!   and pass `Origin` == `Host` validation when `Origin` is present.
//! - Failed auth attempts are atomically rate-limited per client peer (IPv4 or IPv6 `/64`, 10 failures / 60s -> 429)
//!   across `/api/web-auth`, `GET /?t=...`, and failed `X-Token` probes.
//! - `/mcp` is strictly isolated on a dedicated internal `127.0.0.1:0` listener and NEVER served on the web listener.

use std::net::{IpAddr, Ipv6Addr};

use crate::prelude::*;

/// True only in the headless Linux server build (never macOS, Windows, or desktop GUI builds).
pub const ENABLED_ON_THIS_BUILD: bool = cfg!(all(target_os = "linux", not(feature = "window")));

pub const COOKIE_NAME: &str = "fridae_web_session";
const WEB_REQUEST: &str = "web-request";
const WEB_ANSWER: &str = "web-answer";
const MAX_AUTH_FAILS: usize = 10;
const AUTH_WINDOW: Duration = secs(60);
const MAX_TRACKED_IPS: usize = 512;
const MAX_SESSIONS: usize = 64;
const SESSIONS_FILE: &str = "web-sessions.json";
const SESSION_KEPT_SECS: u64 = 30 * 86_400;
/// How often the use of a session is written down.
const SESSION_SEEN_SECS: u64 = 86_400;

/// The pages themselves, as opposed to what they load: not signed in, a browser gets the sign-in page there.
pub fn is_page(path: &str) -> bool { matches!(path, "/" | "/console" | "/chat") }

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
        Self { enabled: true, host: IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), port: None, allowed_hosts: Vec::new() }
    }
}

fn parse_allowed_hosts(raw: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for part in raw.split(',').trimmed() {
        let h = part.to_ascii_lowercase();
        if parse_host_header(&h).is_none() || h.contains(':') {
            bail!("Invalid allowed host `{part}` (expected hostname without port or scheme).");
        }
        if !out.contains(&h) {
            out.push(h);
        }
    }
    Ok(out)
}

fn parse_opt<T>(cli: Option<String>, flag: &str, env_key: &str, env_get: &impl Fn(&str) -> Option<String>, parse: impl Fn(&str) -> Option<T>, hint: &str) -> Result<Option<T>> {
    if let Some(val) = cli {
        return parse(val.trim()).map(Some).ok_or_else(|| format!("Invalid {flag} `{val}` ({hint})."));
    }
    if let Some(v) = env_get(env_key) {
        let t = v.trim();
        if !t.is_empty() {
            return parse(t).map(Some).ok_or_else(|| format!("Invalid {env_key} `{t}` ({hint})."));
        }
    }
    Ok(None)
}

/// Parse `--no-web`, `--web`, `--web-host <ip>`, `--web-port <port>`, `--web-allowed-hosts <csv>` from CLI args,
/// with `FRIDAE_NO_WEB`, `FRIDAE_WEB_HOST`, `FRIDAE_WEB_PORT`, and `FRIDAE_WEB_ALLOWED_HOSTS` environment fallbacks
/// (CLI flags win over environment variables and suppress validation of overridden env values).
pub fn parse_config(args: &[String], env_get: impl Fn(&str) -> Option<String>) -> Result<WebConfig> {
    let (mut cli_enabled, mut cli_host, mut cli_port, mut cli_allowed) = (None, None, None, None);
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let (flag, eq_val) = a.split_once('=').map_or((a, None), |(f, v)| (f, Some(v)));
        match flag {
            "--no-web" if eq_val.is_none() => cli_enabled = Some(false),
            "--web" if eq_val.is_none() => cli_enabled = Some(true),
            "--web-host" | "--web-port" | "--web-allowed-hosts" => {
                let err = match flag {
                    "--web-host" => "--web-host requires an IP address (for example 127.0.0.1 or 0.0.0.0).",
                    "--web-port" => "--web-port requires a port number (1..65535).",
                    _ => "--web-allowed-hosts requires a comma-separated list of hostnames.",
                };
                let val = match eq_val {
                    Some(v) => v.to_string(),
                    None => { i += 1; args.get(i).ok_or(err)?.clone() }
                };
                match flag {
                    "--web-host" => cli_host = Some(val),
                    "--web-port" => cli_port = Some(val),
                    _ => cli_allowed = Some(val),
                }
            }
            _ => {}
        }
        i += 1;
    }

    let enabled = cli_enabled.unwrap_or_else(|| env_get("FRIDAE_NO_WEB").is_none_or(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on")));
    let mut cfg = WebConfig { enabled, ..Default::default() };
    if let Some(host) = parse_opt(cli_host, "--web-host", "FRIDAE_WEB_HOST", &env_get, |t| t.parse::<IpAddr>().ok(), "expected an IP address such as 127.0.0.1 or 0.0.0.0")? {
        cfg.host = host;
    }
    cfg.port = parse_opt(cli_port, "--web-port", "FRIDAE_WEB_PORT", &env_get, |t| t.parse::<u16>().ok().filter(|&p| p > 0), "expected 1..65535")?;
    if let Some(raw) = cli_allowed.or_else(|| env_get("FRIDAE_WEB_ALLOWED_HOSTS")) {
        cfg.allowed_hosts = parse_allowed_hosts(&raw)?;
    }
    Ok(cfg)
}

/// Group peer IPs for rate limiting: IPv4 exact address, IPv6 `/64` prefix (prevents `/64` address rotation resets).
pub fn peer_rate_key(ip: Option<IpAddr>) -> String {
    match ip {
        Some(IpAddr::V4(v4)) => v4.to_string(),
        Some(IpAddr::V6(v6)) => v6.to_ipv4_mapped().map_or_else(|| {
            let s = v6.segments();
            format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
        }, |v4| v4.to_string()),
        None => "unknown".into(),
    }
}

/// A signed-in browser: what its cookie holds, hashed, and when it was last here (to the day).
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Session {
    hash: String,
    seen: u64,
}

fn now_secs() -> u64 { paths::now_secs() as u64 }

/// Live runtime state shared by the headless Linux web UI server.
pub struct WebState {
    pub bind_host: IpAddr,
    pub port: u16,
    pub access_token: String,
    pub allowed_hosts: Vec<String>,
    local_addrs: Vec<String>,
    host_name: String,
    grants: LoginGrants,
    issuance: rc::FailLimit,
    sessions: RwLock<VecDeque<Session>>,
    /// Where they are kept from one start to the next; nowhere in a test that does not ask for it.
    kept_in: Option<PathBuf>,
    fails: rc::FailLimit,
}

impl WebState {
    pub fn new(bind_host: IpAddr, port: u16, access_token: String, allowed_hosts: Vec<String>) -> Self {
        let local_addrs = if bind_host.is_unspecified() { crate::headless::addresses() } else { Vec::new() };
        let host_name = rc::identity().text("name").trim().to_ascii_lowercase();
        Self { bind_host, port, access_token, allowed_hosts, local_addrs, host_name, grants: LoginGrants::default(), issuance: rc::FailLimit::new(secs(60), 10, 1), sessions: RwLock::new(VecDeque::new()), kept_in: None, fails: rc::FailLimit::new(AUTH_WINDOW, MAX_AUTH_FAILS, MAX_TRACKED_IPS) }
    }

    /// The same, with the browsers that were signed in when the server last ran.
    pub fn keeping_sessions(mut self, dir: &Path) -> Self {
        let file = dir.join(SESSIONS_FILE);
        let (mut kept, now): (VecDeque<Session>, _) = (crate::store_util::read_json_or_default(&file), now_secs());
        kept.retain(|s| s.hash.len() == 64 && s.hash.is_hex() && s.seen <= now + SESSION_SEEN_SECS && now.saturating_sub(s.seen) < SESSION_KEPT_SECS);
        kept.truncate(MAX_SESSIONS);
        self.sessions = RwLock::new(kept);
        self.kept_in = Some(file);
        self
    }

    fn keep(&self, sessions: &VecDeque<Session>) {
        let Some(file) = &self.kept_in else { return };
        let bytes = serde_json::to_vec(sessions).unwrap_or_default();
        if let Err(e) = paths::write_atomic_file(file, &bytes, true) { eprintln!("warning: could not keep the signed-in browsers: {e}"); }
    }

    /// How many browsers are signed in.
    pub fn signed_in(&self) -> usize { read_lock(&self.sessions).len() }

    pub fn base_url(&self, host_override: Option<&str>) -> String {
        let host = host_override.owned().unwrap_or_else(|| format_host_for_url(self.bind_host));
        format!("http://{host}:{}/", self.port)
    }

    /// Its address for others on the network, when it listens to them.
    pub fn reached_at(&self) -> String {
        self.base_url(self.local_addrs.iter().find(|a| a.contains('.')).filter(|_| self.bind_host.is_unspecified()).map(String::as_str))
    }

    /// Its settings and addresses for the console. No token is in it.
    pub fn facts(&self) -> Value {
        let mut urls: Vec<String> = self.local_addrs.iter().map(|a| self.base_url(Some(&if a.contains(':') { format!("[{a}]") } else { a.clone() }))).collect();
        if urls.is_empty() { urls.push(self.base_url(None)); }
        let listens = if self.bind_host.is_unspecified() { "network" } else if self.bind_host.is_loopback() { "here" } else { "one" };
        json!({"listens": listens, "port": self.port, "urls": urls, "hosts": self.allowed_hosts, "signed_in": self.signed_in()})
    }

    pub fn login_url(&self, host_override: Option<&str>) -> String {
        format!("{}?t={}", self.base_url(host_override), self.access_token)
    }

    fn link_origin(&self, configured: &str) -> Result<String> {
        let invalid = "Set FRIDAE_WEB_LOGIN_ORIGIN to an allowed HTTPS origin or trusted private IP with port.";
        if configured.is_empty() {
            return Ok(format!("http://{}:{}", if self.bind_host.is_ipv6() { "[::1]" } else { "127.0.0.1" }, self.port));
        }
        let origin = configured.strip_suffix('/').unwrap_or(configured);
        let https = origin.starts_with("https://");
        let authority = origin.strip_prefix("https://").or_else(|| origin.strip_prefix("http://")).ok_or(invalid)?;
        if !authority.bytes().all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b)) || !self.host_allowed(authority) {
            return Err(invalid.into());
        }
        if !https {
            let ip = parse_host_header(authority).and_then(|h| h.parse::<IpAddr>().ok()).ok_or(invalid)?;
            let private = match ip {
                IpAddr::V4(v) => v.is_private(),
                IpAddr::V6(v) => v.is_unique_local(),
            };
            if !ip.is_loopback() && !private { return Err(invalid.into()); }
        }
        Ok(origin.to_string())
    }

    pub fn register_grant(&self, digest: &str) -> Result {
        if self.issuance.record("login") { return Err("Too many link requests. Try again in a minute.".into()); }
        self.grants.register(digest, std::time::Instant::now(), grant_minutes() * 60)
    }

    pub fn paired_grant(&self, digest: &str, configured: &str) -> Result<String> {
        let origin = self.link_origin(configured)?;
        let authority = origin.split_once("://").map_or("", |(_, host)| host);
        let host = parse_host_header(authority).unwrap_or("");
        if host.trim_end_matches('.').eq_ignore_ascii_case("localhost")
            || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified()) {
            return Err("Set FRIDAE_WEB_LOGIN_ORIGIN to an allowed HTTPS origin or trusted private IP with port.".into());
        }
        self.register_grant(digest)?;
        Ok(origin)
    }

    pub fn grant_origin(&self, digest: &str) -> Result<String> {
        let origin = self.link_origin(&std::env::var("FRIDAE_WEB_LOGIN_ORIGIN").unwrap_or_default())?;
        self.register_grant(digest)?;
        Ok(origin)
    }

    pub fn redeem_grant(&self, secret: &str) -> bool {
        self.grants.consume(secret, std::time::Instant::now())
    }

    /// Issue a fresh 256-bit server-tracked session token (evicting oldest if `MAX_SESSIONS` reached).
    pub fn issue_session(&self) -> String {
        let id = rc::random_hex(32);
        let mut sessions = write_lock(&self.sessions);
        while sessions.len() >= MAX_SESSIONS {
            sessions.pop_front();
        }
        sessions.push_back(Session { hash: paths::sha256(&id), seen: now_secs() });
        self.keep(&sessions);
        id
    }

    /// Constant-time check against active server-side session tokens.
    pub fn valid_session(&self, candidate: &str) -> bool {
        if candidate.is_empty() {
            return false;
        }
        let (hash, now) = (paths::sha256(candidate), now_secs());
        let find = |sessions: &VecDeque<Session>| sessions.iter().enumerate().fold(None, |at, (i, s)| if rc::same(&hash, &s.hash) { Some(i) } else { at });
        let (at, stale) = {
            let sessions = read_lock(&self.sessions);
            let at = find(&sessions);
            (at, at.is_some_and(|i| now.saturating_sub(sessions[i].seen) >= SESSION_SEEN_SECS))
        };
        if stale {
            let mut sessions = write_lock(&self.sessions);
            // (looked for again: it may have been signed out in between)
            let Some(i) = find(&sessions) else { return false };
            if now.saturating_sub(sessions[i].seen) >= SESSION_KEPT_SECS {
                sessions.remove(i);
                self.keep(&sessions);
                return false;
            }
            sessions[i].seen = now;
            self.keep(&sessions);
        }
        at.is_some()
    }

    /// Revoke the presented session token (or all sessions if `candidate` is `None`).
    pub fn revoke_session(&self, candidate: Option<&str>) {
        let mut sessions = write_lock(&self.sessions);
        match candidate {
            Some(tok) if !tok.is_empty() => { let hash = paths::sha256(tok); sessions.retain(|s| !rc::same(&hash, &s.hash)); }
            _ => sessions.clear(),
        }
        self.keep(&sessions);
    }

    /// Validate HTTP `Host` header against bind address, local addresses/hostname (on `0.0.0.0`/`::`), and `--web-allowed-hosts`.
    pub fn host_allowed(&self, host_header: &str) -> bool {
        host_allowed_for(host_header, self.bind_host, &self.local_addrs, &self.host_name, &self.allowed_hosts)
    }

    /// Returns `true` if this peer key is currently rate-limited for failed auth attempts.
    pub fn is_rate_limited(&self, peer_key: &str) -> bool {
        self.fails.reached(peer_key)
    }

    /// Atomically check whether `peer_key` is already rate-limited, and record this failed attempt under the same lock.
    /// Returns `true` if the peer has reached or exceeded the limit (`429`).
    pub fn check_and_record_failure(&self, peer_key: &str) -> bool {
        self.fails.record(peer_key)
    }

    /// Clear rate-limit history for `peer_key` after a valid sign-in.
    pub fn clear_failures(&self, peer_key: &str) {
        self.fails.clear(peer_key);
    }

    fn cookie_header(val: &str, extra: &str, secure: bool) -> String {
        format!("{COOKIE_NAME}={val}{extra}; HttpOnly; SameSite=Strict; Path=/{}", if secure { "; Secure" } else { "" })
    }

    pub fn set_session_cookie(session_id: &str, secure: bool) -> String {
        Self::cookie_header(session_id, "", secure)
    }

    pub fn clear_session_cookie(secure: bool) -> String {
        Self::cookie_header("", "; Max-Age=0", secure)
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

/// Extract a named cookie value from an HTTP `Cookie` header without allocating.
pub(crate) fn cookie_value_str<'a>(cookie_header: &'a str, name: &str) -> Option<&'a str> {
    cookie_header.split(';').find_map(|part| {
        let (k, v) = part.trim().split_once('=')?;
        let val = v.trim();
        (k.trim() == name && !val.is_empty()).then_some(val)
    })
}

/// Extract a named cookie value from an HTTP `Cookie` header.
#[cfg(test)]
pub fn cookie_value(cookie_header: &str, name: &str) -> Option<String> {
    cookie_value_str(cookie_header, name).map(str::to_string)
}

/// Strictly parse an HTTP `Host` header into its bare host (without port or IPv6 brackets), validating any optional `:port`.
pub fn parse_host_header(host_header: &str) -> Option<&str> {
    let raw = host_header.trim();
    if raw.is_empty() || raw.bytes().any(|b| b <= 0x20 || matches!(b, b'/' | b'\\' | b'@' | b'?' | b'#')) {
        return None;
    }
    let valid_port = |p: &str| p.parse::<u16>().ok().filter(|&n| n > 0).is_some();
    if let Some(rest) = raw.strip_prefix('[') {
        let (ip_str, after) = rest.split_once(']')?;
        ip_str.parse::<Ipv6Addr>().ok()?;
        return (after.is_empty() || after.strip_prefix(':').is_some_and(valid_port)).then_some(ip_str);
    }
    if let Some((host, port_str)) = raw.split_once(':') {
        return (!host.is_empty() && !port_str.contains(':') && valid_port(port_str)).then_some(host);
    }
    Some(raw)
}

/// Validate the HTTP `Host` header against the bind address, local interface IPs / hostname (when bound to `0.0.0.0`/`::`),
/// and any explicit `--web-allowed-hosts` entries to prevent DNS rebinding.
pub fn host_allowed_for(host_header: &str, bind_host: IpAddr, local_addrs: &[String], host_name: &str, allowed_hosts: &[String]) -> bool {
    let Some(host) = parse_host_header(host_header) else { return false };
    if host.eq_ignore_ascii_case("localhost") || matches!(host, "127.0.0.1" | "::1") || allowed_hosts.iter().any(|h| h.eq_ignore_ascii_case(host)) {
        return true;
    }
    if bind_host.is_loopback() {
        return false;
    }
    if bind_host.is_unspecified() {
        let hb = host.as_bytes();
        let nb = host_name.as_bytes();
        let is_local_name = !nb.is_empty()
            && hb.len() == nb.len() + 6
            && hb[..nb.len()].eq_ignore_ascii_case(nb)
            && hb[nb.len()..].eq_ignore_ascii_case(b".local");
        return local_addrs.iter().any(|a| a.eq_ignore_ascii_case(host))
            || (!host_name.is_empty() && (host.eq_ignore_ascii_case(host_name) || is_local_name));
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
    orig.is_empty()
        || orig
            .strip_prefix("http://")
            .or_else(|| orig.strip_prefix("https://"))
            .is_some_and(|rest| rest.split('/').next().unwrap_or("").eq_ignore_ascii_case(host_header.trim()))
}

/// Print-friendly startup banner lines for the headless Linux web UI.
pub fn banner_lines(bind_host: IpAddr, port: u16, addresses: &[String]) -> String {
    let ui_list = if bind_host.is_unspecified() {
        let urls: Vec<String> = addresses.iter().map(|a| format!("http://{a}:{port}/")).collect();
        if urls.is_empty() { format!("http://127.0.0.1:{port}/") } else { urls.join(", ") }
    } else {
        let host = format_host_for_url(bind_host);
        format!("http://{host}:{port}/")
    };
    let note = if bind_host.is_loopback() {
        format!("  SSH tunnel:   ssh -L {port}:127.0.0.1:{port} <user>@<server>\n")
    } else {
        "  Note: HTTP is unencrypted on LAN — use SSH tunneling, Tailscale, or a local TLS proxy.\n".to_string()
    };
    format!("  Local web UI: {ui_list}\n{note}  Print the web UI link anytime: fridae-headless --web-url\n")
}

/// `--web-url`: ask the running headless copy for its active web UI URL & sign-in link via private 0600 files.
pub fn ask_web_url(lock_dir: &Path, dir: &Path, wait: Duration) -> Result<Value> {
    rc::ipc_ask(lock_dir, dir, WEB_REQUEST, WEB_ANSWER, wait)
}

/// Running copy's side: answer a `--web-url` request waiting in `dir`.
pub fn answer_web_request(dir: &Path, describe: impl Fn() -> Result<Value>) -> bool {
    rc::ipc_answer(dir, WEB_REQUEST, WEB_ANSWER, describe)
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

/// Self-contained Fridae-styled sign-in gate HTML served to unauthenticated browsers on the headless Linux web UI.
pub fn login_page_html(host_name: &str, version: &str, error_msg: Option<&str>) -> String {
    let (name_html, ver_html) = (escape_html(host_name), escape_html(version));
    let err_html = match error_msg.nonempty() {
        Some(e) => format!(r#"<p id="err" class="err" role="alert">{}</p>"#, escape_html(e)),
        None => r#"<p id="err" class="err" role="alert" hidden></p>"#.into(),
    };
    format!(
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<link rel="icon" type="image/png" href="/logo.png">
<title>Fridae · Sign in ({name_html})</title>
<style>
:root {{ --bg:#0c0c0e; --panel:#141418; --card:#19191f; --text:#f4f4f5; --dim:#a1a1aa; --faint:#71717a; --line:rgba(255,255,255,.09); --line-strong:rgba(255,255,255,.16); --accent:#f4f4f5; --ink:#0c0c0e; --bad:#ff6467; --bad-bg:rgba(229,72,77,.14); --r-s:8px; --r-l:16px; }}
@media (prefers-color-scheme: light) {{ :root {{ --bg:#fafafa; --panel:#f4f4f5; --card:#fff; --text:#18181b; --dim:#52525b; --line:rgba(0,0,0,.09); --line-strong:rgba(0,0,0,.16); --accent:#18181b; --ink:#fafafa; --bad:#dc2626; --bad-bg:rgba(220,38,38,.1); }} .brand img {{ filter:invert(1); }} }}
* {{ box-sizing:border-box; }}
html, body {{ height:100%; margin:0; background:var(--bg); color:var(--text); font:14px/1.55 "Geist",-apple-system,BlinkMacSystemFont,"Segoe UI",system-ui,sans-serif; -webkit-font-smoothing:antialiased; }}
body {{ display:grid; place-items:center; padding:24px; }}
main {{ width:min(420px,100%); padding:28px; border-radius:var(--r-l); background:var(--card); border:1px solid var(--line-strong); box-shadow:0 24px 64px rgba(0,0,0,.28); }}
.brand {{ display:flex; align-items:center; gap:10px; margin-bottom:18px; }}
.brand img {{ width:24px; height:24px; display:block; }}
.brand strong {{ font-size:15px; font-weight:600; letter-spacing:-.01em; }}
.badge {{ margin-left:auto; padding:2px 8px; border-radius:var(--r-s); border:1px solid var(--line); font-size:11px; color:var(--dim); }}
h1 {{ margin:0 0 6px; font-size:19px; line-height:1.3; font-weight:600; letter-spacing:-.015em; }}
.sub {{ margin:0 0 18px; color:var(--dim); font-size:13px; }}
label {{ display:block; margin-bottom:6px; font-size:12px; font-weight:500; color:var(--dim); }}
input {{ width:100%; height:38px; padding:0 12px; border-radius:var(--r-s); border:1px solid var(--line-strong); background:var(--panel); color:var(--text); font:13px ui-monospace,SFMono-Regular,Menlo,monospace; outline:none; }}
input:focus {{ border-color:var(--accent); }}
button {{ width:100%; height:38px; margin-top:12px; border:0; border-radius:var(--r-s); background:var(--accent); color:var(--ink); font:500 13px/1 inherit; cursor:pointer; }}
button:disabled {{ opacity:.55; cursor:default; }}
.err {{ margin:12px 0 0; padding:8px 10px; border-radius:var(--r-s); background:var(--bad-bg); color:var(--bad); font-size:12.5px; }}
.err[hidden] {{ display:none; }}
.hint {{ margin:18px 0 0; padding-top:14px; border-top:1px solid var(--line); color:var(--faint); font-size:12px; line-height:1.5; }}
code {{ padding:1px 5px; border-radius:4px; background:var(--panel); border:1px solid var(--line); color:var(--dim); font-size:11.5px; white-space:nowrap; }}
</style>
</head>
<body>
<main>
  <div class="brand"><img src="/logo.png" alt=""><strong>Fridae</strong><span class="badge">{name_html} · v{ver_html}</span></div>
  <h1>Sign in to this server</h1>
  <p class="sub">Enter the access token from <code>fridae-headless --web-url</code> to open the full web interface.</p>
  <form id="f">
    <label for="tok">Access token</label>
    <input id="tok" name="token" type="password" autocomplete="current-password" placeholder="Paste access token…" required autofocus>
    <button id="go" type="submit">Unlock web UI</button>
    {err_html}
  </form>
  <p class="hint">Need the link or token again? Run <code>fridae-headless --web-url</code> on <strong>{name_html}</strong>.</p>
</main>
<script>
const $ = (id) => document.getElementById(id), f = $("f"), tok = $("tok"), go = $("go"), err = $("err");
// Fragments stay out of request targets. Scrub before the first asynchronous operation.
if (location.pathname === "/web-login") {{
  (async () => {{
    const token = location.hash.slice(1);
    history.replaceState(null, "", "/");
    go.disabled = true;
    try {{
      if (/^[a-f0-9]{{64}}$/.test(token)) {{
        const r = await fetch("/api/web-redeem", {{
          method: "POST", redirect: "error", cache: "no-store",
          headers: {{ "Content-Type": "application/json", "X-Fridae-Web": "1" }},
          body: JSON.stringify({{ token }})
        }});
        if (r.ok && (await r.json()).ok) return location.replace("/");
      }}
    }} catch {{}}
    err.textContent = "This sign-in link is invalid or expired. Request a fresh link or enter your access token.";
    err.hidden = false;
    go.disabled = false;
  }})();
}}
f.addEventListener("submit", async (e) => {{
  e.preventDefault();
  const v = tok.value.trim(); if (!v) return;
  go.disabled = true; err.hidden = true;
  try {{
    const r = await fetch("/api/web-auth", {{ method: "POST", headers: {{ "Content-Type": "application/json", "X-Fridae-Web": "1" }}, body: JSON.stringify({{ token: v }}) }});
    const j = await r.json().catch(() => ({{}}));
    if (r.ok && j.ok) return location.replace(location.pathname === "/chat" ? "/chat" : "/");
    err.textContent = j.error || (r.status === 429 ? "Too many attempts. Wait a minute and try again." : "That token did not match.");
    err.hidden = false; tok.select();
  }} catch {{
    err.textContent = "Could not reach the Fridae server."; err.hidden = false;
  }} finally {{ go.disabled = false; }}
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
    fn a_browser_stays_signed_in_when_the_server_starts_again() {
        let dir = paths::test_dir("web-sessions");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let start = || WebState::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 47528, rc::random_hex(32), vec![]).keeping_sessions(&dir);
        let (first, file) = (start(), dir.join(SESSIONS_FILE));
        let (one, two) = (first.issue_session(), first.issue_session());
        // what is kept opens nothing by itself, and only its owner reads it
        let kept = fs::read_to_string(&file).unwrap();
        assert!(!kept.contains(&one) && !kept.contains(&two), "{kept}");
        assert!(!first.valid_session(&paths::sha256(&one)));
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&file).unwrap().permissions()) & 0o777, 0o600);
        let second = start();
        assert!(second.valid_session(&one) && second.valid_session(&two) && second.signed_in() == 2);
        // signed out stays signed out
        second.revoke_session(Some(&one));
        let third = start();
        assert!(!third.valid_session(&one) && third.valid_session(&two));
        third.revoke_session(None);
        assert_eq!(start().signed_in(), 0);
        // left alone for a month, or a file that is no list: nobody is signed in
        let id = "ab".repeat(32);
        let write = |seen: u64| fs::write(&file, json!([{"hash": paths::sha256(&id), "seen": seen}]).to_string()).unwrap();
        write(now_secs() - SESSION_KEPT_SECS - 1);
        assert!(!start().valid_session(&id));
        write(now_secs() - 3 * SESSION_SEEN_SECS);
        assert!(start().valid_session(&id));
        let seen: Vec<Session> = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        assert!(now_secs() - seen[0].seen < 60, "its use is written down");
        fs::write(&file, "{oops").unwrap();
        assert_eq!(start().signed_in(), 0);
        let _ = fs::remove_dir_all(&dir);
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

#[test]
fn single_use_login_grants() {
    let grants = LoginGrants::default();
    let now = std::time::Instant::now();
    let first = grants.issue(now, 300).unwrap();
    for _ in 0..4 { assert!(grants.issue(now, 300).is_some()); }
    assert!(grants.issue(now, 300).is_none());
    assert!(!grants.consume("invalid", now));
    std::thread::scope(|scope| {
        let attempts: Vec<_> = (0..8).map(|_| scope.spawn(|| grants.consume(&first, now))).collect();
        assert_eq!(attempts.into_iter().map(|t| t.join().unwrap() as usize).sum::<usize>(), 1);
    });
    let last = grants.issue(now, 60).unwrap();
    assert!(!grants.consume(&last, now + std::time::Duration::from_secs(60)));
    assert!(grants.issue(now + std::time::Duration::from_secs(300), 300).is_some());
}

/// How long a sign-in link lasts.
pub fn grant_minutes() -> u64 {
    std::env::var("FRIDAE_WEB_LOGIN_MINUTES").ok().and_then(|v| v.parse().ok()).unwrap_or(5).clamp(1, 15)
}

pub fn fresh_secret() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| "Could not generate a login secret.")?;
    Ok(crate::paths::hex(&bytes))
}

type Grant = (String, std::time::Instant);

#[derive(Default)]
pub(crate) struct LoginGrants(RwLock<Vec<Grant>>);

impl LoginGrants {
    pub(crate) fn digest(secret: &str) -> String {
        use sha2::Digest;
        crate::paths::hex(&sha2::Sha256::digest(secret.as_bytes()))
    }

    #[cfg(test)]
    fn issue(&self, now: std::time::Instant, seconds: u64) -> Option<String> {
        let secret = fresh_secret().ok()?;
        self.register(&Self::digest(&secret), now, seconds).ok()?;
        Some(secret)
    }

    fn register(&self, digest: &str, now: std::time::Instant, seconds: u64) -> Result {
        if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Invalid login request.".into());
        }
        let mut grants = write_lock(&self.0);
        grants.retain(|(_, until)| *until > now);
        if grants.len() >= 5 || grants.iter().any(|(hash, _)| hash == digest) {
            return Err("Link unavailable. Wait for an outstanding link to expire.".into());
        }
        grants.push((digest.to_owned(), now + std::time::Duration::from_secs(seconds.clamp(60, 900))));
        Ok(())
    }

    fn consume(&self, secret: &str, now: std::time::Instant) -> bool {
        if secret.len() != 64 { return false; }
        let digest = Self::digest(secret);
        let mut grants = write_lock(&self.0);
        grants.retain(|(_, until)| *until > now);
        let Some(index) = grants.iter().position(|(hash, _)| *hash == digest) else { return false; };
        grants.swap_remove(index);
        true
    }
}



#[test]
fn startup_banner_contains_no_credentials() {
    for host in ["127.0.0.1", "0.0.0.0"] {
        let banner = banner_lines(host.parse().unwrap(), 9999, &[]);
        assert!(banner.contains("127.0.0.1:9999"));
        assert!(!banner.contains("?t=") && !banner.contains('#'));
    }
}

#[test]
fn private_link_issuance() {
    let ws = WebState::new("127.0.0.1".parse().unwrap(), 1234, String::new(), vec!["login.example".into()]);
    assert!(ws.link_origin("https://login.example").is_ok());
    for bad in ["http://login.example", "https://unexpected.example", "https://login.example@evil", "https://login.example/path"] {
        assert!(ws.link_origin(bad).is_err());
    }
    assert!(ws.link_origin("http://127.0.0.1:1234").is_ok());
    let secret = fresh_secret().unwrap();
    let digest = LoginGrants::digest(&secret);
    assert!(ws.register_grant(&digest).is_ok());
    assert!(ws.register_grant(&digest).is_err());
    assert!(!ws.redeem_grant(&digest));
    assert!(ws.redeem_grant(&secret));
    assert!(!ws.redeem_grant(&secret));
}

#[test]
fn missing_paired_origin_never_spends_a_web_grant() {
    let ws = WebState::new("10.0.1.8".parse().unwrap(), 47528, String::new(), vec![]);
    let digest = LoginGrants::digest(&fresh_secret().unwrap());
    for addr in ["", "http://localhost:47528", "http://127.0.0.1:47528", "http://[::1]:47528"] {
        assert!(ws.paired_grant(&digest, addr).unwrap_err().contains("FRIDAE_WEB_LOGIN_ORIGIN"));
    }
    assert!(ws.paired_grant(&digest, "http://10.0.1.8:47528").is_ok());
}
