//! What both sides of remote control share: this computer's identity, secure random values, and the pairing proof.
//!
//! A computer that lets others connect ("the host") shows a pairing code. The computer that connects ("the
//! client") never sends the code itself: it sends a proof made from the code, the host's certificate fingerprint as
//! the client saw it, and the client's own id. The host makes the same proof with its own fingerprint; they match
//! only when both know the code and nobody sat in between with a different certificate. The host then answers with
//! its own confirmation, made from the same key and the token it gives, so the client saves only a computer that
//! knew the code as well. The key is slow to make (PBKDF2, 200 000 rounds) so a recorded proof cannot be tried
//! against every code in the five minutes a code lasts.

use std::{
    collections::{BTreeMap, VecDeque},
    fs,
    io::{self, BufRead},
    net::{IpAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::Mutex,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(crate) use crate::store_util::err_json;
use crate::prelude::*;
use crate::store_util;

/// The port the host listens on (TLS); when it is taken, the next free one up to `LISTEN_PORT + 9`.
pub const LISTEN_PORT: u16 = 47530;
/// The UDP port hosts answer "who is there" on.
pub const DISCOVER_PORT: u16 = 47529;
/// What a client broadcasts to find hosts.
pub const DISCOVER_ASK: &[u8] = b"FRIDAE?1";
/// The letters a pairing code is made of (no 0/O, 1/I/L).
pub const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
pub const CODE_LEN: usize = 10;
pub const PROOF_ROUNDS: u32 = 200_000;

/// What the page is told where remote control cannot run (a system that is neither Windows nor Unix).
pub const NOT_HERE: &str = "Only on Windows, Mac and Linux.";

/// Whether this system can let other computers connect and pair with them: Windows (its key store, DPAPI and
/// Schannel) and macOS (the Mac's own TLS, a key file only this user can read: see `remote_host::cert`).
/// Linux runs the Mac's code: native-tls is OpenSSL there, and the certificate is made by the system's openssl.
pub const SUPPORTED: bool = cfg!(any(windows, unix));

/// Where remote control's own files are (`dir`), without making the folder: every AI's rules keep it from them
/// (`paths::app_protected`, `paths::app_secrets`).
pub fn folder() -> PathBuf {
    crate::paths::private_dir().join("remote")
}

/// Answers leave as soon as they are written. Without this a small one waited some 40 ms for the other side's
/// acknowledgement (Nagle's algorithm against delayed ones). Each accepted connection takes it from its listener.
pub fn no_delay(listener: &TcpListener) {
    #[cfg(unix)]
    type Owned = std::os::fd::OwnedFd;
    #[cfg(windows)]
    type Owned = std::os::windows::io::OwnedSocket;
    if let Ok(socket) = listener.try_clone() {
        let _ = TcpStream::from(Owned::from(socket)).set_nodelay(true);
    }
}

/// Ensures `d` exists and, on Unix, is readable/writable only by this user (`0o700`).
pub(crate) fn ensure_private_dir(d: &Path) -> io::Result<()> {
    fs::create_dir_all(d)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(d, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

/// The folder for remote control's own files (identity, paired devices, saved computers): outside the work
/// folder, the projects and the kit, so no AI is handed it. On a Mac or Linux only this user may open it.
pub fn dir() -> PathBuf {
    let d = folder();
    let _ = ensure_private_dir(&d);
    d
}

/// Write a file of remote control's whole, readable only by this user on a Mac or Linux (Windows keeps the folder
/// private to the user already): written beside and renamed over, so a crash mid-write never leaves half a file.
pub fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = private_tmp(path, bytes)?;
    let done = crate::paths::rename_over(&tmp, path);
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    done
}

/// `write_private` for a file that must be made once: never written over. Err with `AlreadyExists` when another
/// thread or copy of the app made it first (the caller then reads theirs).
pub fn write_private_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = private_tmp(path, bytes)?;
    // a hard link is made whole or not at all, and never over a file that is there
    let done = fs::hard_link(&tmp, path);
    let _ = fs::remove_file(&tmp);
    done
}

/// `bytes` in a new file beside `path`, readable only by this user, named so that two writers never share it.
fn private_tmp(path: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let name = path.file_name().map(|n| n.shown()).unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.{}.tmp", random_hex(8)));
    let mut open = fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    if let Err(e) = open.open(&tmp).and_then(|mut f| io::Write::write_all(&mut f, bytes).and_then(|_| f.sync_all())) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(tmp)
}

/// Fill `buf` from the system's secure random source.
pub fn random(buf: &mut [u8]) { getrandom::fill(buf).expect("the system's secure random source failed"); }
pub fn random_hex(bytes: usize) -> String { let mut b = vec![0u8; bytes]; random(&mut b); hex(&b) }
pub fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }

/// A new pairing code: `CODE_LEN` letters from `CODE_ALPHABET` (shown as two groups of five with a dash).
pub fn new_code() -> String {
    let lim = 256 - 256 % CODE_ALPHABET.len();
    let mut out = String::with_capacity(CODE_LEN);
    while out.len() < CODE_LEN {
        let mut b = [0u8; 16];
        random(&mut b);
        // only bytes below the largest multiple of the alphabet's size, so every letter is as likely
        out.extend(b.into_iter().filter(|&x| (x as usize) < lim).take(CODE_LEN - out.len()).map(|x| CODE_ALPHABET[x as usize % CODE_ALPHABET.len()] as char));
    }
    out
}

/// A code as typed: capitals, with spaces and dashes left out.
pub fn normal_code(typed: &str) -> String {
    typed.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect()
}

/// A code as shown: `ABCDE-FGHJK`.
pub fn show_code(code: &str) -> String {
    let c = normal_code(code);
    if c.len() == CODE_LEN { format!("{}-{}", &c[..5], &c[5..]) } else { c }
}

pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut k = [0u8; 64];
    if key.len() > 64 { k[..32].copy_from_slice(&Sha256::digest(key)); } else { k[..key.len()].copy_from_slice(key); }
    let inner = Sha256::new().chain_update(k.map(|b| b ^ 0x36)).chain_update(msg).finalize();
    Sha256::new().chain_update(k.map(|b| b ^ 0x5c)).chain_update(inner).finalize().into()
}

/// PBKDF2-HMAC-SHA256 with a 32-byte result (one block).
pub fn pbkdf2_sha256(password: &[u8], salt: &[u8], rounds: u32) -> [u8; 32] {
    let mut u = hmac_sha256(password, &[salt, &1u32.to_be_bytes()].concat());
    let mut out = u;
    for _ in 1..rounds {
        u = hmac_sha256(password, &u);
        out.iter_mut().zip(u).for_each(|(o, x)| *o ^= x);
    }
    out
}

/// Both halves of pairing, from one slow key: `client` is what the client sends to show it knows the code, and
/// `confirm(token)` what the host sends back with the token to show it knows the code too.
pub struct Proof {
    pub client: String,
    key: [u8; 32],
}

impl Proof {
    /// The host's half (lowercase hex), for the token it gives: HMAC of `host|<token>` with the key.
    pub fn confirm(&self, token: &str) -> String {
        hex(&hmac_sha256(&self.key, format!("host|{token}").as_bytes()))
    }
}

/// The pairing proof. The key is PBKDF2-HMAC-SHA256 of the normalised code, salted with
/// `fridae-pair-v1|<certificate fingerprint>|<client id>`; the client's half is the HMAC of `client` with it
/// (lowercase hex). Each side works out the key once.
pub fn proof(code: &str, fingerprint: &str, client_id: &str) -> Proof {
    let salt = format!("fridae-pair-v1|{}|{}", fingerprint.to_ascii_lowercase(), client_id);
    let key = pbkdf2_sha256(normal_code(code).as_bytes(), salt.as_bytes(), PROOF_ROUNDS);
    Proof { client: hex(&hmac_sha256(&key, b"client")), key }
}

/// Compare two strings in time that does not depend on where they differ.
pub fn same(a: &str, b: &str) -> bool { a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0 }
/// The SHA-256 of a device token, as the host keeps it (lowercase hex): the token itself is never stored there.
pub fn token_hash(token: &str) -> String { hex(&Sha256::digest(token.as_bytes())) }
/// This computer: `{id, name, system_name}`. The id is made once and kept (`identity.json`); the name is the one
/// the user gave it in Settings › Other computers (kept there too), or else the computer's own (`system_name`).
pub fn identity() -> Value { identity_at(&dir()) }

fn identity_at(d: &Path) -> Value {
    let path = d.join("identity.json");
    let saved: Value = store_util::read_json_or_default(&path);
    let id = saved.str("id").filter(|s| s.len() == 32).map(str::to_string).unwrap_or_else(|| {
        let id = random_hex(16);
        let mine = json!({"id": id}).to_string();
        // made once: when another thread made it first, its id is the one
        match write_private_new(&path, mine.as_bytes()) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                let theirs: Value = store_util::read_json_or_default(&path);
                theirs.str("id").filter(|s| s.len() == 32).map(str::to_string).unwrap_or_else(|| {
                    // what is there is not a whole identity (left by an older copy): replaced
                    let _ = write_private(&path, mine.as_bytes());
                    id
                })
            }
            _ => id,
        }
    });
    let given = saved.str("name").map(|s| store_util::sanitize_single_line(s, 60)).nonempty();
    json!({"id": id, "name": given.unwrap_or_else(computer_name), "system_name": computer_name()})
}

/// Give this computer a name of the user's own (shown here and on their other computers); blank brings back the
/// system's.
pub fn set_name(name: &str) {
    set_name_at(&dir(), name)
}

fn set_name_at(d: &Path, name: &str) {
    let id = identity_at(d)["id"].clone();
    let name = store_util::sanitize_single_line(name, 60);
    let v = if name.is_empty() { json!({"id": id}) } else { json!({"id": id, "name": name}) };
    let _ = write_private(&d.join("identity.json"), v.to_string().as_bytes());
}

/// The computer's own name, as its owner sees it elsewhere: Windows' COMPUTERNAME; a Mac's name from Sharing
/// (`scutil --get ComputerName`); elsewhere its host name without a domain. (HOSTNAME is a shell's variable, not
/// exported to a program started by systemd, Docker or a Mac's Finder, so it is only the last resort.) Read once.
pub fn computer_name() -> String {
    static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    NAME.get_or_init(|| {
        let tidy = |s: String| -> Option<String> { Some(s.trim().to_string()).filter(|s| !s.is_empty() && s != "localhost") };
        #[cfg(target_os = "macos")]
        let own = crate::paths::Start::run_output(std::process::Command::new("/usr/sbin/scutil").args(["--get", "ComputerName"])).ok().filter(|o| o.status.success()).and_then(|o| tidy(String::from_utf8_lossy(&o.stdout).into_owned()));
        #[cfg(not(target_os = "macos"))]
        let own: Option<String> = None;
        std::env::var("COMPUTERNAME")
            .ok()
            .and_then(tidy)
            .or(own)
            .or_else(|| host_name().and_then(|h| tidy(short_host(&h))))
            .or_else(|| std::env::var("HOSTNAME").ok().and_then(tidy))
            .unwrap_or_else(|| "This computer".into())
    })
    .clone()
}

/// The host name with its domain left off ("debian.lan" -> "debian", "Mac.local" -> "Mac").
fn short_host(h: &str) -> String {
    h.split('.').next().unwrap_or(h).to_string()
}

#[cfg(unix)]
fn host_name() -> Option<String> {
    let mut buf = [0u8; 256];
    // SAFETY: gethostname writes at most buf.len() bytes into buf, which outlives the call
    let ok = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) } == 0;
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    ok.then(|| String::from_utf8_lossy(&buf[..end]).into_owned())
}

#[cfg(not(unix))]
fn host_name() -> Option<String> {
    None
}

// ------------------------------------------------------------------ shared HTTP / remote / IPC helpers

pub(crate) fn unix_now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) }
/// Validates a device or machine identifier: 1..=64 ASCII alphanumerics, `-`, or `_`.
pub(crate) fn id_ok(id: &str) -> bool { (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') }
/// Strips control characters, trims, clamps to `max` chars, and substitutes `fallback` when empty.
pub(crate) fn clean_text(raw: &str, max: usize, fallback: &str) -> String { let n = store_util::sanitize_single_line(raw, max); if n.is_empty() { fallback.into() } else { n } }
/// Formats an IP address plainly, unwrapping IPv4-mapped IPv6 addresses to IPv4.
pub(crate) fn plain_ip(ip: IpAddr) -> String {
    match ip { IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or_else(|| ip.to_string(), |v4| v4.to_string()), IpAddr::V4(_) => ip.to_string() }
}
pub(crate) fn ok_json() -> Value { json!({"ok": true}) }

/// True when a MIME content-type could execute script if rendered by a browser.
pub(crate) fn is_scriptable_type(ctype: &str) -> bool {
    let base = ctype.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    matches!(base.as_str(), "text/html" | "application/xhtml+xml" | "image/svg+xml" | "text/javascript" | "application/javascript" | "text/xml" | "application/xml" | "text/ecmascript")
        || base.ends_with("+xml") || base.contains("script")
}

/// Decodes `%XX` escapes in a URL segment or query value (optionally mapping `+` to space).
pub(crate) fn unescape_url(s: &str, plus_space: bool) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::with_capacity(s.len()), 0);
    while i < b.len() {
        if b[i] == b'%' && let Some(v) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(if plus_space && b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Returns the raw value of query parameter `key` from `url`, if present.
pub(crate) fn query_param<'a>(url: &'a str, key: &str) -> Option<&'a str> {
    url.split_once('?')?.1.split('&').find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| v))
}

/// Reads one HTTP/1.1 line up to `limit` bytes, stripping trailing `\r\n`.
pub(crate) fn read_http_line<R: BufRead>(r: &mut R, limit: u64) -> io::Result<String> {
    let mut raw = Vec::new();
    io::Read::take(r, limit).read_until(b'\n', &mut raw)?;
    match raw.last() {
        Some(b'\n') => Ok(String::from_utf8_lossy(&raw).trim_end_matches(['\r', '\n']).to_string()),
        None => Err(io::ErrorKind::UnexpectedEof.into()),
        Some(_) => Err(io::ErrorKind::InvalidData.into()),
    }
}

/// Reads HTTP/1.1 header lines until the blank line, bounded by `max_headers` and `limit` bytes/line.
pub(crate) fn read_http_headers<R: BufRead>(r: &mut R, limit: u64, max_headers: usize) -> io::Result<Vec<(String, String)>> {
    let mut heads = Vec::new();
    loop {
        let line = read_http_line(r, limit)?;
        if line.is_empty() { return Ok(heads); }
        if heads.len() >= max_headers { return Err(io::ErrorKind::InvalidData.into()); }
        if let Some((k, v)) = line.split_once(':') { heads.push((k.trim().into(), v.trim().into())); }
    }
}

/// Parses a hex chunk-size line (ignoring optional `;ext` parameters).
pub(crate) fn parse_chunk_size(line: &str) -> Option<u64> { u64::from_str_radix(line.split(';').next().unwrap_or("").trim(), 16).ok() }
pub(crate) fn header_val<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> { headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str()) }
pub(crate) fn is_chunked(headers: &[(String, String)]) -> bool { headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("Transfer-Encoding") && v.to_ascii_lowercase().contains("chunked")) }
pub(crate) fn content_length(headers: &[(String, String)]) -> Option<u64> { header_val(headers, "Content-Length").and_then(|v| v.parse().ok()) }
pub(crate) fn wants_close(headers: &[(String, String)]) -> bool { headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("Connection") && v.split(',').any(|t| t.trim().eq_ignore_ascii_case("close"))) }
pub(crate) fn no_response_body(method: &str, status: u16) -> bool { method == "HEAD" || status == 204 || status == 304 || (100..200).contains(&status) }

/// Private 0600 file-based request/response IPC used by `--pair` and `--web-url`.
pub(crate) fn ipc_ask(lock_dir: &Path, dir: &Path, req_file: &str, ans_file: &str, wait: Duration) -> Result<Value, String> {
    if !crate::headless::Lock::held(lock_dir) {
        return Err(crate::headless::NOT_RUNNING.into());
    }
    let nonce = random_hex(8);
    let (req_path, ans_path) = (dir.join(req_file), dir.join(ans_file));
    let _ = fs::remove_file(&ans_path);
    write_private(&req_path, nonce.as_bytes()).str_err()?;
    let start = Instant::now();
    while start.elapsed() < wait {
        if let Ok(text) = fs::read_to_string(&ans_path)
            && let Ok(v) = serde_json::from_str::<Value>(&text)
            && v["nonce"] == nonce.as_str()
        {
            let _ = fs::remove_file(&ans_path);
            return match v.str("error") {
                Some(e) => Err(e.to_string()),
                None => Ok(v),
            };
        }
        thread::sleep(Duration::from_millis(100));
    }
    let _ = fs::remove_file(&req_path);
    Err(crate::headless::NOT_RUNNING.into())
}

/// Running copy's side of `ipc_ask`: answers a waiting nonce request in `dir`.
pub(crate) fn ipc_answer(dir: &Path, req_file: &str, ans_file: &str, describe: impl FnOnce() -> Result<Value, String>) -> bool {
    let req_path = dir.join(req_file);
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
        m.set("nonce", json!(nonce));
    }
    let _ = write_private(&dir.join(ans_file), payload.to_string().as_bytes());
    true
}

/// Enumerates active non-loopback IPv4 adapter `(address, prefix_len)` pairs on Windows.
#[cfg(windows)]
pub(crate) fn ipv4_adapters() -> Vec<(std::net::Ipv4Addr, u8)> {
    use windows_sys::Win32::{
        Foundation::ERROR_BUFFER_OVERFLOW,
        NetworkManagement::{
            IpHelper::{GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses, IF_TYPE_SOFTWARE_LOOPBACK, IP_ADAPTER_ADDRESSES_LH},
            Ndis::IfOperStatusUp,
        },
        Networking::WinSock::AF_INET,
    };
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size: u32 = 16 * 1024;
    let mut buf: Vec<u64> = Vec::new();
    // SAFETY: the buffer is as large as `size` says; the system fills a linked list inside it, read only while `buf` lives.
    unsafe {
        let mut tries = 0;
        loop {
            buf.resize((size as usize).div_ceil(8), 0);
            let r = GetAdaptersAddresses(AF_INET as u32, flags, std::ptr::null(), buf.as_mut_ptr().cast(), &mut size);
            if r == 0 {
                break;
            }
            tries += 1;
            if r != ERROR_BUFFER_OVERFLOW || tries > 3 {
                return Vec::new();
            }
        }
        let mut out = Vec::new();
        let mut a = buf.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        while !a.is_null() {
            let ad = &*a;
            if ad.OperStatus == IfOperStatusUp && ad.IfType != IF_TYPE_SOFTWARE_LOOPBACK {
                let mut u = ad.FirstUnicastAddress;
                while !u.is_null() {
                    let ua = &*u;
                    let sa = ua.Address.lpSockaddr.cast::<u8>();
                    if !sa.is_null() && ua.Address.iSockaddrLength >= 8 && *sa.cast::<u16>() == AF_INET {
                        let ip = std::net::Ipv4Addr::new(*sa.add(4), *sa.add(5), *sa.add(6), *sa.add(7));
                        out.push((ip, ua.OnLinkPrefixLength));
                    }
                    u = ua.Next;
                }
            }
            a = ad.Next;
        }
        out
    }
}

/// Counts failed attempts by who made them. With `most` of them inside `window`, that one is turned away. At most
/// `peers` are kept in mind.
pub(crate) struct FailLimit {
    window: Duration,
    most: usize,
    peers: usize,
    fails: Mutex<BTreeMap<String, VecDeque<Instant>>>,
}

impl FailLimit {
    pub(crate) const fn new(window: Duration, most: usize, peers: usize) -> Self {
        Self { window, most, peers, fails: Mutex::new(BTreeMap::new()) }
    }

    fn prune(&self, q: &mut VecDeque<Instant>, now: Instant) {
        while q.front().is_some_and(|t| now.duration_since(*t) > self.window) {
            q.pop_front();
        }
    }

    pub(crate) fn reached(&self, who: &str) -> bool {
        let mut map = lock(&self.fails);
        let Some(q) = map.get_mut(who) else { return false };
        self.prune(q, Instant::now());
        q.len() >= self.most
    }

    /// Counts one more, unless the limit is reached already: then true.
    pub(crate) fn record(&self, who: &str) -> bool {
        let mut map = lock(&self.fails);
        let now = Instant::now();
        if map.len() >= self.peers && !map.contains_key(who) {
            map.retain(|_, q| q.back().is_some_and(|t| now.duration_since(*t) <= self.window));
            if map.len() >= self.peers && let Some(oldest) = map.iter().min_by_key(|(_, q)| q.back().copied()).map(|(k, _)| k.clone()) {
                map.remove(&oldest);
            }
        }
        let q = map.entry(who.to_string()).or_default();
        self.prune(q, now);
        let reached = q.len() >= self.most;
        if !reached { q.push_back(now); }
        reached
    }

    pub(crate) fn clear(&self, who: &str) { lock(&self.fails).remove(who); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_computer_has_a_name_of_its_own() {
        assert_eq!(short_host("debian.lan"), "debian");
        assert_eq!(short_host("Mac.local"), "Mac");
        assert_eq!(short_host("tower"), "tower");
        let n = computer_name();
        assert!(!n.trim().is_empty() && !n.contains('\n'), "{n:?}");
        #[cfg(unix)]
        assert_ne!(n, "This computer", "a Unix computer always has a host name");
    }

    #[test]
    fn a_name_given_in_settings_wins_and_clearing_it_brings_the_system_name_back() {
        let d = std::env::temp_dir().join(format!("fridae-name-{}", random_hex(6)));
        fs::create_dir_all(&d).unwrap();
        let first = identity_at(&d);
        assert_eq!(first["name"], computer_name(), "no name given: the system's own");
        assert_eq!(first["system_name"], computer_name());
        set_name_at(&d, "  Studio\u{1b}[2J tower  ");
        let named = identity_at(&d);
        assert_eq!(named["name"], "Studio[2J tower", "trimmed, control characters dropped");
        assert_eq!(named["id"], first["id"], "renaming keeps the id");
        set_name_at(&d, &"x".repeat(200));
        assert_eq!(identity_at(&d)["name"].as_str().unwrap().chars().count(), 60, "at most 60 characters");
        set_name_at(&d, "   ");
        let back = identity_at(&d);
        assert_eq!((back["name"].clone(), back["id"].clone()), (json!(computer_name()), first["id"].clone()));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn hmac_rfc4231_case_2() {
        assert_eq!(hex(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
    }

    #[test]
    fn hmac_long_key_rfc4231_case_6() {
        assert_eq!(
            hex(&hmac_sha256(&[0xaa; 131], b"Test Using Larger Than Block-Size Key - Hash Key First")),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    #[test]
    fn pbkdf2_known_vectors() {
        assert_eq!(hex(&pbkdf2_sha256(b"password", b"salt", 1)), "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b");
        assert_eq!(hex(&pbkdf2_sha256(b"password", b"salt", 4096)), "c5e478d59288c841aa530db6845c4c8d962893a001ce4e11a4963873aa98134a");
    }

    #[test]
    fn codes_are_ten_letters_from_the_alphabet() {
        for _ in 0..50 {
            let c = new_code();
            assert_eq!(c.len(), CODE_LEN);
            assert!(c.bytes().all(|b| CODE_ALPHABET.contains(&b)));
        }
        assert_ne!(new_code(), new_code());
    }

    #[test]
    fn codes_are_typed_loosely_and_shown_with_a_dash() {
        assert_eq!(normal_code(" abcde-fghjk "), "ABCDEFGHJK");
        assert_eq!(show_code("abcdefghjk"), "ABCDE-FGHJK");
    }

    #[test]
    fn proof_depends_on_code_fingerprint_and_client() {
        let p = proof("ABCDE-FGHJK", "AA11", "c1").client;
        assert_eq!(p, proof("abcdefghjk", "aa11", "c1").client);
        assert_eq!(p.len(), 64);
        assert_ne!(p, proof("ABCDEFGHJM", "aa11", "c1").client);
        assert_ne!(p, proof("ABCDEFGHJK", "aa12", "c1").client);
        assert_ne!(p, proof("ABCDEFGHJK", "aa11", "c2").client);
    }

    #[test]
    fn one_slow_key_makes_the_clients_proof_and_the_hosts_confirmation() {
        let p = proof("ABCDE-FGHJK", "AA11", "c1");
        let key = pbkdf2_sha256(b"ABCDEFGHJK", b"fridae-pair-v1|aa11|c1", PROOF_ROUNDS);
        assert_eq!(p.client, hex(&hmac_sha256(&key, b"client")));
        let c = p.confirm("tok");
        assert_eq!(c, hex(&hmac_sha256(&key, b"host|tok")));
        // neither gives away the other, nor the key; the confirmation is for this token and this code only
        assert_ne!(c, p.client);
        assert_ne!(p.client, hex(&key));
        assert_ne!(c, p.confirm("tok2"));
        assert_ne!(c, proof("ABCDEFGHJM", "aa11", "c1").confirm("tok"));
    }

    #[test]
    fn private_files_are_written_whole_and_only_this_user_may_read_them() {
        let d = crate::paths::test_dir("remote-private");
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let f = d.join("machines.json");
        fs::write(&f, "old").unwrap();
        write_private(&f, b"new").unwrap();
        assert_eq!(fs::read_to_string(&f).unwrap(), "new");
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1, "no temporary file is left behind");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }

    #[test]
    fn same_compares_whole_strings() {
        assert!(same("abc", "abc"));
        assert!(!same("abc", "abd"));
        assert!(!same("abc", "abcd"));
    }
}
