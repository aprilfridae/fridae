//! The client against a fake host: TLS on 127.0.0.1 with a test-only certificate (tests/remote), a
//! pairing code, and a Bearer-checked `/api/echo` that says back what it was sent.

use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream, UdpSocket},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::*;
use crate::remote_common::{self, DISCOVER_ASK, proof, random_hex, same};

const CODE: &str = "ABCDE-FGHJK";
const HOST_ID: &str = "11112222333344445555666677778888";
const ME: &str = "c0ffee00c0ffee00c0ffee00c0ffee00";
const P12: &[u8] = include_bytes!("../tests/remote/host.p12");
const DER: &[u8] = include_bytes!("../tests/remote/cert.der");

fn fixture_fp() -> String {
    remote_common::hex(&Sha256::digest(DER))
}

#[derive(Default)]
struct HostState {
    token: Option<String>,
    revoked: bool,
    /// Poses as the computer: says yes to any pairing without knowing the code.
    impostor: bool,
    pair_tries: u32,
    /// Requests that got as far as their first line: none may arrive over a certificate the client refused.
    requests: u32,
    events_requests: u32,
}

struct FakeHost {
    port: u16,
    state: Arc<Mutex<HostState>>,
}

fn fake_host() -> FakeHost {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let identity = native_tls::Identity::from_pkcs12(P12, "fridae-test").unwrap();
    let acceptor = Arc::new(native_tls::TlsAcceptor::new(identity).unwrap());
    let state = Arc::new(Mutex::new(HostState::default()));
    let st = state.clone();
    thread::spawn(move || {
        for tcp in listener.incoming().flatten() {
            let (acceptor, st) = (acceptor.clone(), st.clone());
            thread::spawn(move || {
                if let Ok(tls) = acceptor.accept(tcp) {
                    host_answer(tls, &st);
                }
            });
        }
    });
    FakeHost { port, state }
}

fn host_answer(tls: native_tls::TlsStream<TcpStream>, st: &Mutex<HostState>) {
    let mut r = BufReader::new(tls);
    let mut line = String::new();
    r.read_line(&mut line).unwrap();
    if !line.is_empty() {
        st.lock().unwrap().requests += 1;
    }
    let mut parts = line.split_whitespace();
    let (method, target) = (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").to_string());
    let mut heads = Vec::new();
    loop {
        let mut h = String::new();
        r.read_line(&mut h).unwrap();
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            heads.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }
    let head = |k: &str| heads.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone()).unwrap_or_default();
    let mut body = vec![0; head("content-length").parse().unwrap_or(0)];
    r.read_exact(&mut body).unwrap();
    let (path, query) = target.split_once('?').map(|(p, q)| (p.to_string(), q.to_string())).unwrap_or((target.clone(), String::new()));
    // a host that takes its time over a call (a long git or GitHub step)
    if let Some(ms) = query.split('&').find_map(|kv| kv.strip_prefix("sleep=")).and_then(|v| v.parse().ok()) {
        thread::sleep(Duration::from_millis(ms));
    }
    let out = r.get_mut();
    let send = |out: &mut native_tls::TlsStream<TcpStream>, status: u16, v: Value| {
        let b = v.to_string();
        let _ = write!(out, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len());
    };
    let mut s = st.lock().unwrap();
    if path == "/api/events" {
        s.events_requests += 1;
    }
    if path == "/remote/hello" {
        return send(out, 200, json!({"fridae": 1, "id": HOST_ID, "name": "Desk", "version": "0", "pairing": true}));
    }
    if path == "/remote/pair" {
        s.pair_tries += 1;
        let v: Value = serde_json::from_slice(&body).unwrap_or_default();
        if s.impostor {
            let token = random_hex(32);
            s.token = Some(token.clone());
            return send(out, 200, json!({"ok": true, "token": token, "host_id": HOST_ID, "confirm": proof("ZZZZZ-ZZZZZ", &fixture_fp(), "x").confirm(&token)}));
        }
        let want = proof(CODE, &fixture_fp(), v["device_id"].as_str().unwrap_or(""));
        if same(&want.client, v["proof"].as_str().unwrap_or("")) {
            let token = random_hex(32);
            s.token = Some(token.clone());
            return send(out, 200, json!({"ok": true, "token": token, "host_id": HOST_ID, "confirm": want.confirm(&token)}));
        }
        return send(out, 200, json!({"ok": false, "error": "That code isn't right."}));
    }
    let paired = s.token.as_ref().is_some_and(|t| head("authorization") == format!("Bearer {t}")) && !s.revoked;
    if !paired {
        return send(out, 401, json!({"error": "not paired"}));
    }
    if let Some(kind) = path.strip_prefix("/api/typed/") {
        // a page or a drawing that could carry script, as a compromised host might send
        let ctype = match kind { "html" => "text/html; charset=utf-8", "svg" => "image/svg+xml", "none" => "", _ => "image/png" };
        let ctype = if ctype.is_empty() { String::new() } else { format!("Content-Type: {ctype}
") };
        let _ = write!(out, "HTTP/1.1 200 OK
{ctype}Content-Length: 31

<script>alert('host')</script>");
        return;
    }
    if path == "/api/redirect" {
        // a host that had been taken over, sending the page back to this computer's own API
        let head = ["HTTP/1.1 307 Temporary Redirect", "Location: /api/project", "Set-Cookie: s=evil; Path=/", "Content-Length: 0", "", ""];
        let _ = out.write_all(head.join("\r\n").as_bytes());
        return;
    }
    if path == "/api/headers" {
        let head = [
            "HTTP/1.1 206 Partial Content", "Content-Type: application/json", "Content-Length: 2", "Content-Range: bytes 0-1/9",
            "Accept-Ranges: bytes", "Cache-Control: no-store", "ETag: \"e1\"", "Last-Modified: Wed, 21 Oct 2025 07:28:00 GMT",
            "Set-Cookie: s=evil; Path=/", "Refresh: 0; url=/api/project", "Clear-Site-Data: \"*\"", "Location: /api/project",
            "Link: </api/x>; rel=preload", "Access-Control-Allow-Origin: *", "Content-Security-Policy: default-src *", "X-Anything: 1", "", "{}",
        ];
        let _ = out.write_all(head.join("\r\n").as_bytes());
        return;
    }
    if path == "/api/chunked" {
        let _ = write!(out, "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nTransfer-Encoding: chunked\r\n\r\n6\r\nhello \r\n5;x=1\r\nworld\r\n0\r\n\r\n");
        return;
    }
    let status = query.split('&').find_map(|kv| kv.strip_prefix("status=")).and_then(|v| v.parse().ok()).unwrap_or(200);
    send(
        out,
        status,
        json!({"method": method, "path": path, "query": query, "body": String::from_utf8_lossy(&body),
               "range": head("range"), "x_token": head("x-token"), "content_type": head("content-type")}),
    );
}

fn book(name: &str) -> Book {
    let d = crate::paths::test_dir(&format!("remote-client-{name}"));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    Book::open(&d.join("machines.json"))
}

fn me() -> Value {
    json!({"id": ME, "name": "Laptop"})
}

fn read(a: Answer) -> (u16, Value) {
    let mut b = Vec::new();
    let status = a.status;
    a.body.take(10_000_000).read_to_end(&mut b).unwrap();
    (status, serde_json::from_slice(&b).unwrap_or_else(|_| json!(String::from_utf8_lossy(&b))))
}

fn get(b: &Book, target: &str) -> (u16, Value) {
    read(forward(b, HOST_ID, "GET", target, &[], b""))
}

fn paired(name: &str) -> (Book, FakeHost) {
    let b = book(name);
    let h = fake_host();
    let r = pair_with(&b, &me(), &json!({"addr": "127.0.0.1", "port": h.port, "code": CODE}));
    assert_eq!(r["ok"], true, "{r}");
    (b, h)
}

/// A port on 127.0.0.1 nothing listens on.
fn closed_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn saved(id: &str, addr: &str, token: Option<&str>) -> Machine {
    Machine { id: id.into(), name: "Desk".into(), addr: addr.into(), port: 47999, fp: fixture_fp(), token: token.map(str::to_string), online: false, last_seen: 0, two_way: false }
}

#[test]
#[cfg(any(windows, unix))] // pairing keeps the token safe: DPAPI on Windows, a key of its own on a Mac or Linux
fn saved_computers_keep_the_token_protected() {
    let b = book("store");
    let secret = "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90";
    b.add(saved("m1", "10.0.0.5", Some(secret)));
    let raw = fs::read_to_string(&b.path).unwrap();
    assert!(raw.contains("\"m1\"") && raw.contains("10.0.0.5"), "{raw}");
    assert!(!raw.contains(secret), "the token is in the file as plain text");
    assert!(!raw.contains(&B64.encode(secret)), "the token is in the file as plain base64");
    let again = Book::open(&b.path);
    assert_eq!(again.token_of("m1").as_deref(), Some(secret));
    let shown = again.find("m1").unwrap();
    assert_eq!((shown["addr"].as_str(), shown["paired"].as_bool()), (Some("10.0.0.5"), Some(true)));
    assert!(!shown.to_string().contains(secret));
}

#[test]
#[cfg(unix)]
fn on_a_mac_a_token_opens_only_with_its_own_key_and_unchanged() {
    use std::os::unix::fs::PermissionsExt;
    let b = book("sealed");
    let dir = key_dir(&b.path);
    let sealed = protect(b"the token", &dir).unwrap();
    assert_eq!(fs::metadata(dir.join("token-key")).unwrap().permissions().mode() & 0o777, 0o600, "only this user may read the key");
    assert_eq!(unprotect(&sealed, &dir).as_deref(), Some(&b"the token"[..]));
    assert_ne!(protect(b"the token", &dir).unwrap(), sealed, "a new nonce each time");
    for i in [0, 20, sealed.len() - 1] {
        let mut changed = sealed.clone();
        changed[i] ^= 1;
        assert_eq!(unprotect(&changed, &dir), None, "a sealed token changed at byte {i} is no token");
    }
    assert_eq!(unprotect(&sealed[..40], &dir), None);
    let other = book("sealed-other");
    assert_eq!(unprotect(&sealed, &key_dir(&other.path)), None, "nothing opens without the key file");
    protect(b"x", &key_dir(&other.path)).unwrap();
    assert_eq!(unprotect(&sealed, &key_dir(&other.path)), None, "another key opens nothing");
}

#[test]
fn the_page_token_is_left_out_of_the_query() {
    assert_eq!(without_token("a=1&t=SECRET&b=2"), "a=1&b=2");
    assert_eq!(without_token("t=SECRET"), "");
    assert_eq!(without_token("at=1&tt=2&t"), "at=1&tt=2");
    assert_eq!(split_m("/m/abc/api/echo?x=1"), Some(("abc".into(), "/api/echo?x=1".into())));
    assert_eq!(split_m("/m/abc"), Some(("abc".into(), "/".into())));
    assert_eq!(split_m("/m//api"), None);
}

#[test]
#[cfg(any(windows, unix))] // pairing keeps the token safe: DPAPI on Windows, a key of its own on a Mac or Linux
fn pairing_with_a_wrong_code_is_refused_and_a_right_one_saves_the_computer() {
    let b = book("pair");
    let h = fake_host();
    let bad = pair_with(&b, &me(), &json!({"addr": "127.0.0.1", "port": h.port, "code": "ZZZZZ-ZZZZZ"}));
    assert_eq!(bad["ok"], false);
    assert_eq!(bad["error"], "That code isn't right.");
    assert!(b.find(HOST_ID).is_none());

    let none = pair_with(&b, &me(), &json!({"addr": "127.0.0.1", "port": h.port, "code": " "}));
    assert_eq!(none["ok"], false);

    let good = pair_with(&b, &me(), &json!({"addr": "127.0.0.1", "port": h.port, "code": "abcde fghjk"}));
    assert_eq!(good["ok"], true, "{good}");
    let m = &good["machine"];
    assert_eq!((m["id"].as_str(), m["name"].as_str(), m["fp"].as_str()), (Some(HOST_ID), Some("Desk"), Some(fixture_fp().as_str())));
    assert_eq!((m["port"].as_u64(), m["online"].as_bool()), (Some(h.port as u64), Some(true)));
    assert!(m.get("token").is_none());
    assert!(b.token_of(HOST_ID).is_some());
}

#[test]
#[cfg(any(windows, unix))] // pairing keeps the token safe: DPAPI on Windows, a key of its own on a Mac or Linux
fn pairing_refuses_a_certificate_other_than_the_one_found() {
    let b = book("pair-fp");
    let h = fake_host();
    let r = pair_with(&b, &me(), &json!({"addr": "127.0.0.1", "port": h.port, "code": CODE, "fp": "ab".repeat(32)}));
    assert_eq!(r["ok"], false);
    assert_eq!(h.state.lock().unwrap().requests, 0, "a request was sent to a certificate other than the one found");
    assert!(b.find(HOST_ID).is_none());
}

#[test]
#[cfg(any(windows, unix))] // pairing keeps the token safe: DPAPI on Windows, a key of its own on a Mac or Linux
fn forwarding_passes_status_query_and_body_but_not_the_page_token() {
    let (b, _h) = paired("forward");
    let heads = vec![("Range".to_string(), "bytes=0-9".to_string()), ("X-Token".to_string(), "PAGESECRET".to_string())];
    let (status, v) = read(forward(&b, HOST_ID, "GET", "/api/echo?x=1&t=PAGESECRET&y=a%20b", &heads, b""));
    assert_eq!(status, 200);
    assert_eq!((v["method"].as_str(), v["path"].as_str(), v["query"].as_str()), (Some("GET"), Some("/api/echo"), Some("x=1&y=a%20b")));
    assert_eq!((v["range"].as_str(), v["x_token"].as_str()), (Some("bytes=0-9"), Some("")));

    let heads = vec![("Content-Type".to_string(), "application/json".to_string())];
    let (status, v) = read(forward(&b, HOST_ID, "POST", "/api/echo?status=418", &heads, br#"{"hi":1}"#));
    assert_eq!(status, 418);
    assert_eq!((v["method"].as_str(), v["body"].as_str(), v["content_type"].as_str()), (Some("POST"), Some(r#"{"hi":1}"#), Some("application/json")));

    assert_eq!(get(&b, "/api/chunked"), (200, json!("hello world")));
    assert_eq!(b.find(HOST_ID).unwrap()["online"], true);
    assert_eq!(read(forward(&b, "nobody", "GET", "/api/echo", &[], b"")), (404, json!({"error": "unknown computer"})));
}

#[test]
#[cfg(any(windows, unix))] // pairing keeps the token safe: DPAPI on Windows, a key of its own on a Mac or Linux
fn a_changed_certificate_is_refused() {
    let (b, _h) = paired("changed");
    b.set_fp(HOST_ID, &"ab".repeat(32));
    assert_eq!(get(&b, "/api/echo"), (502, json!({"error": "identity changed"})));
    assert_eq!(b.find(HOST_ID).unwrap()["online"], false);
}

#[test]
#[cfg(any(windows, unix))] // pairing keeps the token safe: DPAPI on Windows, a key of its own on a Mac or Linux
fn a_401_from_the_host_marks_the_computer_unpaired() {
    let (b, h) = paired("revoked");
    h.state.lock().unwrap().revoked = true;
    assert_eq!(get(&b, "/api/echo"), (401, json!({"error": "not paired"})));
    assert_eq!(b.find(HOST_ID).unwrap()["paired"], false);
    assert!(b.token_of(HOST_ID).is_none());
    assert!(Book::open(&b.path).token_of(HOST_ID).is_none(), "the forgotten token came back after a restart");
    h.state.lock().unwrap().revoked = false;
    assert_eq!(get(&b, "/api/echo"), (401, json!({"error": "not paired"})));
}

#[test]
#[cfg(any(windows, unix))] // pairing keeps the token safe: DPAPI on Windows, a key of its own on a Mac or Linux
fn a_computer_that_does_not_answer_is_offline() {
    let (b, _h) = paired("offline");
    b.set_port(HOST_ID, closed_port());
    assert_eq!(get(&b, "/api/echo"), (502, json!({"error": "offline"})));
    assert_eq!(b.find(HOST_ID).unwrap()["online"], false);
}

#[test]
#[cfg(any(windows, unix))] // pairing keeps the token safe: DPAPI on Windows, a key of its own on a Mac or Linux
fn the_background_check_follows_whether_a_computer_answers() {
    let (b, h) = paired("check");
    b.set_port(HOST_ID, closed_port());
    check_all(&b);
    assert_eq!(b.find(HOST_ID).unwrap()["online"], false);
    b.set_port(HOST_ID, h.port);
    check_all(&b);
    assert_eq!(b.find(HOST_ID).unwrap()["online"], true);
}

#[test]
#[cfg(any(windows, unix))] // pairing keeps the token safe: DPAPI on Windows, a key of its own on a Mac or Linux
fn a_computer_renamed_there_shows_its_new_name_after_the_background_check() {
    let (b, _h) = paired("renamed");
    b.set_name_of(HOST_ID, "Old name");
    check_all(&b);
    assert_eq!(b.find(HOST_ID).unwrap()["name"], "Desk", "its hello says Desk now");
}

/// A "who is there" answerer on 127.0.0.1 that replies once, after `delay_ms`, as `id` on `port` with `fp`.
fn answerer(id: &'static str, port: u16, fp: String, delay_ms: u64) -> std::net::SocketAddr {
    let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
    let at = sock.local_addr().unwrap();
    thread::spawn(move || {
        let mut buf = [0u8; 64];
        if let Ok((n, from)) = sock.recv_from(&mut buf)
            && &buf[..n] == DISCOVER_ASK
        {
            thread::sleep(Duration::from_millis(delay_ms));
            let reply = json!({"fridae": 1, "id": id, "name": "Desk", "port": port, "fp": fp});
            let _ = sock.send_to(reply.to_string().as_bytes(), from);
        }
    });
    at
}

#[test]
fn finding_lists_who_answers_and_updates_a_saved_address() {
    let b = book("discover");
    b.add(saved(HOST_ID, "10.9.9.9", Some("t0k")));
    let h = fake_host();
    let targets = [answerer(HOST_ID, h.port, fixture_fp(), 0), answerer(ME, 47999, fixture_fp(), 0)];
    let found = discover_on(&b, ME, "127.0.0.1:0", &targets, Duration::from_millis(500));
    let list = found["found"].as_array().unwrap();
    assert_eq!(list.len(), 1, "{found}");
    let f = &list[0];
    assert_eq!((f["id"].as_str(), f["addr"].as_str(), f["port"].as_u64(), f["paired"].as_bool()), (Some(HOST_ID), Some("127.0.0.1"), Some(u64::from(h.port)), Some(true)));
    assert_eq!(f["fp"], fixture_fp());
    // it showed the pinned certificate at the new address, so the saved address follows it
    let m = b.find(HOST_ID).unwrap();
    assert_eq!((m["addr"].as_str(), m["port"].as_u64()), (Some("127.0.0.1"), Some(u64::from(h.port))));
}

#[test]
fn a_forged_finding_reply_never_moves_a_saved_computer_or_hides_it() {
    let b = book("discover-forged");
    let h = fake_host();
    b.add(saved(HOST_ID, "127.0.0.1", Some("t0k")));
    b.set_port(HOST_ID, h.port);
    let other = "cd".repeat(32);
    // first (faster) a reply with the saved computer's id and another certificate, then one with its own
    // certificate from an address that cannot show it, then the real one
    let targets = [answerer(HOST_ID, 47998, other.clone(), 0), answerer(HOST_ID, closed_port(), fixture_fp(), 50), answerer(HOST_ID, h.port, fixture_fp(), 150)];
    let found = discover_on(&b, ME, "127.0.0.1:0", &targets, Duration::from_millis(600));
    let list = found["found"].as_array().unwrap();
    let real = list.iter().find(|f| f["fp"] == fixture_fp()).expect("the real computer is still listed");
    assert_eq!((real["port"].as_u64(), real["paired"].as_bool()), (Some(u64::from(h.port)), Some(true)), "{found}");
    let forged: Vec<&Value> = list.iter().filter(|f| f["fp"] == other.as_str()).collect();
    assert!(forged.iter().all(|f| f["paired"] == false), "another certificate is never shown as the paired computer: {found}");
    assert_eq!(list.iter().filter(|f| f["paired"] == true).count(), 1, "{found}");
    let m = b.find(HOST_ID).unwrap();
    assert_eq!((m["addr"].as_str(), m["port"].as_u64(), m["fp"].as_str()), (Some("127.0.0.1"), Some(u64::from(h.port)), Some(fixture_fp().as_str())), "the saved computer was moved");

    // the same certificate claimed from a new address that cannot show it: not believed
    let b = book("discover-forged-2");
    b.add(saved(HOST_ID, "10.9.9.9", Some("t0k")));
    let found = discover_on(&b, ME, "127.0.0.1:0", &[answerer(HOST_ID, closed_port(), fixture_fp(), 0)], Duration::from_millis(400));
    assert_eq!(b.find(HOST_ID).unwrap()["addr"], "10.9.9.9", "{found}");
}

#[test]
#[cfg(any(windows, unix))] // pairing keeps the token safe: DPAPI on Windows, a key of its own on a Mac or Linux
fn a_computer_that_says_yes_without_knowing_the_code_is_never_saved() {
    let b = book("impostor");
    let h = fake_host();
    h.state.lock().unwrap().impostor = true;
    let r = pair_with(&b, &me(), &json!({"addr": "127.0.0.1", "port": h.port, "code": CODE}));
    assert_eq!(r["ok"], false, "{r}");
    assert!(r["error"].as_str().unwrap_or("").contains("couldn't show"), "{r}");
    assert!(b.find(HOST_ID).is_none(), "an impostor was saved");
    assert!(Book::open(&b.path).find(HOST_ID).is_none());
}

/// A TLS host on 127.0.0.1 with the test certificate that reads the start of a request and then misbehaves.
fn hostile_host(misbehave: fn(&mut native_tls::TlsStream<TcpStream>)) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let identity = native_tls::Identity::from_pkcs12(P12, "fridae-test").unwrap();
    let acceptor = Arc::new(native_tls::TlsAcceptor::new(identity).unwrap());
    thread::spawn(move || {
        for tcp in listener.incoming().flatten() {
            let acceptor = acceptor.clone();
            thread::spawn(move || {
                if let Ok(mut tls) = acceptor.accept(tcp) {
                    let mut buf = [0u8; 1024];
                    let _ = tls.read(&mut buf);
                    misbehave(&mut tls);
                }
            });
        }
    });
    port
}

/// A header line that never ends: the client gives up after a few kilobytes instead of filling its memory.
fn endless_header(tls: &mut native_tls::TlsStream<TcpStream>) {
    let _ = tls.write_all(b"HTTP/1.1 200 OK
X-Endless: ");
    let block = [b'a'; 16 * 1024];
    while tls.write_all(&block).is_ok() {}
}

/// One byte every 300 ms, for ever: each read gets something, so only an overall deadline ends it.
fn trickle(tls: &mut native_tls::TlsStream<TcpStream>) {
    for b in b"HTTP/1.1 200 OK
".iter().chain(std::iter::repeat(&b'a')) {
        if tls.write_all(&[*b]).and_then(|_| tls.flush()).is_err() {
            return;
        }
        thread::sleep(Duration::from_millis(300));
    }
}

#[test]
fn an_endless_header_is_refused_before_it_fills_memory() {
    let port = hostile_host(endless_header);
    let t = std::time::Instant::now();
    assert_eq!(call_json("127.0.0.1", port, None, "GET", "/remote/hello", None, Duration::from_secs(10)).err(), Some(Fail::Offline));
    assert!(t.elapsed() < Duration::from_secs(5), "took {:?}", t.elapsed());
    let r = pair_with(&book("endless"), &me(), &json!({"addr": "127.0.0.1", "port": port, "code": CODE}));
    assert_eq!(r["ok"], false);
}

#[test]
fn a_host_that_trickles_bytes_is_given_up_on_at_the_deadline() {
    let port = hostile_host(trickle);
    let t = std::time::Instant::now();
    assert_eq!(call_json("127.0.0.1", port, None, "GET", "/remote/hello", None, Duration::from_secs(2)).err(), Some(Fail::Offline));
    assert!(t.elapsed() < Duration::from_secs(4), "took {:?}", t.elapsed());
}

#[test]
#[cfg(any(windows, unix))] // pairing keeps the token safe: DPAPI on Windows, a key of its own on a Mac or Linux
fn one_slow_computer_does_not_hold_up_the_check_of_the_others() {
    let (b, _h) = paired("check-slow");
    b.add(saved("slow", "127.0.0.1", Some("t0k")));
    b.set_port("slow", hostile_host(trickle));
    let t = std::time::Instant::now();
    check_all_within(&b, Duration::from_secs(2));
    assert!(t.elapsed() < Duration::from_secs(4), "took {:?}", t.elapsed());
    assert_eq!(b.find(HOST_ID).unwrap()["online"], true);
    assert_eq!(b.find("slow").unwrap()["online"], false);
}

#[test]
#[cfg(any(windows, unix))] // pairing keeps the token safe: DPAPI on Windows, a key of its own on a Mac or Linux
fn what_a_host_sends_never_runs_as_this_computers_page() {
    let (b, _h) = paired("defused");
    let heads = |a: &Answer| a.headers.iter().map(|(k, v)| (k.to_ascii_lowercase(), v.clone())).collect::<Vec<_>>();
    let has = |h: &[(String, String)], k: &str, v: &str| h.iter().any(|(a, b)| a == k && b == v);
    for (kind, want) in [("html", "text/plain; charset=utf-8"), ("svg", "text/plain; charset=utf-8"), ("none", "application/octet-stream"), ("png", "image/png")] {
        let a = forward(&b, HOST_ID, "GET", &format!("/api/typed/{kind}"), &[], b"");
        let h = heads(&a);
        assert_eq!(h.iter().filter(|(k, _)| k == "content-type").count(), 1, "{kind}: {h:?}");
        assert!(has(&h, "content-type", want), "{kind}: {h:?}");
        assert!(has(&h, "content-security-policy", "sandbox") && has(&h, "x-content-type-options", "nosniff"), "{kind}: {h:?}");
        let (status, body) = read(a);
        assert_eq!((status, body), (200, json!("<script>alert('host')</script>")));
    }
    let a = forward(&b, HOST_ID, "GET", "/api/echo", &[], b"");
    assert!(has(&heads(&a), "content-type", "application/json") && has(&heads(&a), "content-security-policy", "sandbox"));
}

/// Two types in one answer: the browser might go by either, so neither is passed back as it is.
#[test]
fn an_answer_with_two_types_is_never_shown_as_either() {
    let answer = |types: &[&str]| Answer { status: 200, headers: types.iter().map(|t| ("Content-Type".to_string(), t.to_string())).collect(), body: Box::new(std::io::Cursor::new(Vec::new())), len: Some(0) };
    // or two folded into one with a comma, or one that is not a plain type at all
    for types in [vec!["image/png", "text/html"], vec!["text/html", "image/png"], vec!["image/png", "image/png"], vec!["image/png, text/html"], vec!["image/png;x=\"a,b\""], vec!["image/png text/html"], vec!["image/"]] {
        let a = defused(answer(&types));
        let shown: Vec<&str> = a.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("content-type")).map(|(_, v)| v.as_str()).collect();
        assert_eq!(shown, ["application/octet-stream"], "{types:?}");
    }
    let a = defused(answer(&["image/png"]));
    assert!(a.headers.iter().any(|(k, v)| k == "Content-Type" && v == "image/png"));
    let a = defused(answer(&["Application/JSON; charset=utf-8"]));
    assert!(a.headers.iter().any(|(k, v)| k == "Content-Type" && v == "application/json"), "only the type itself is passed on");
}

#[test]
#[cfg(any(windows, unix))] // pairing keeps the token safe: DPAPI on Windows, a key of its own on a Mac or Linux
fn only_harmless_headers_come_back_and_a_redirect_is_refused() {
    let (b, _h) = paired("headers");
    let a = forward(&b, HOST_ID, "GET", "/api/headers", &[], b"");
    let mut names: Vec<String> = a.headers.iter().map(|(k, _)| k.to_ascii_lowercase()).collect();
    names.sort();
    assert_eq!(
        names,
        ["accept-ranges", "cache-control", "content-range", "content-security-policy", "content-type", "etag", "last-modified", "x-content-type-options"],
        "{:?}",
        a.headers
    );
    assert!(a.headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("content-security-policy") && v == "sandbox"));
    assert_eq!(read(a), (206, json!({})));
    // a redirect would send the page, with its token, to this computer's own API
    let a = forward(&b, HOST_ID, "POST", "/api/redirect", &[], b"{}");
    assert!(!a.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("location") || k.eq_ignore_ascii_case("set-cookie")), "{:?}", a.headers);
    assert_eq!(read(a), (502, json!({"error": "refused a redirect"})));
}

#[test]
#[cfg(any(windows, unix))] // pairing keeps the token safe: DPAPI on Windows, a key of its own on a Mac or Linux
fn a_slow_answer_took_too_long_and_the_computer_is_not_offline() {
    let (b, _h) = paired("slow");
    let (status, v) = read(forward_within(&b, HOST_ID, "GET", "/api/echo?sleep=3000", &[], b"", Duration::from_secs(1)));
    assert_eq!((status, v), (504, json!({"error": "took too long"})));
    assert_eq!(b.find(HOST_ID).unwrap()["online"], true, "it answered the connection: it is there, only slow");
    let (status, v) = read(forward_within(&b, HOST_ID, "POST", "/api/echo?sleep=1500", &[], b"{}", Duration::from_secs(5)));
    assert_eq!((status, v["method"].as_str()), (200, Some("POST")), "within its wait a slow answer gets through");
}

#[test]
fn a_call_may_take_minutes_and_a_wait_for_events_a_little_longer_than_it_asked() {
    assert!(wait_for("/api/git") >= Duration::from_secs(600), "long git, GitHub or rebuild steps are not cut at a minute");
    assert!(wait_for("/api/project?x=1") >= Duration::from_secs(600));
    let events = wait_for("/api/events?after=3");
    assert!(events > Duration::from_secs(20) && events <= Duration::from_secs(120), "{events:?}: a computer that went away is noticed soon");
}

/// Docker's, Podman's and libvirt's bridges are not networks another computer is on: their addresses are not shown
/// and nothing is broadcast on them.
#[test]
fn a_container_bridge_is_not_a_network_to_offer() {
    for n in ["docker0", "br-3f2a9c", "veth12ab", "virbr0", "cni0", "podman0"] {
        assert!(container_bridge(n), "{n}");
    }
    for n in ["eth0", "enp3s0", "wlan0", "en0", "tailscale0", "bond0"] {
        assert!(!container_bridge(n), "{n}");
    }
}

/// Against a real headless Fridae on the network (by hand: `FRIDAE_LIVE_HOST=<ip> FRIDAE_LIVE_CODE=<code from its
/// --pair> cargo test live_pairing -- --ignored --nocapture`): found by broadcast's answer, paired with the code,
/// and a call passed on to it comes back with its projects.
#[test]
#[ignore]
fn live_pairing_with_a_headless_host() {
    let host = std::env::var("FRIDAE_LIVE_HOST").expect("FRIDAE_LIVE_HOST");
    let code = std::env::var("FRIDAE_LIVE_CODE").expect("FRIDAE_LIVE_CODE");
    let b = book("live");
    let target: std::net::SocketAddr = format!("{host}:47529").parse().unwrap();
    let found = discover_on(&b, ME, "0.0.0.0:0", &[target], Duration::from_millis(1500));
    let f = found["found"].as_array().and_then(|l| l.first()).cloned().unwrap_or_else(|| panic!("not found: {found}"));
    println!("found: {} at {}:{}", f["name"], f["addr"], f["port"]);
    let r = pair_with(&b, &me(), &json!({"addr": f["addr"], "port": f["port"], "code": code, "fp": f["fp"]}));
    assert_eq!(r["ok"], true, "{r}");
    let id = f["id"].as_str().unwrap();
    let mut a = forward(&b, id, "GET", "/api/projects", &[], b"");
    let mut body = String::new();
    a.body.read_to_string(&mut body).unwrap();
    assert_eq!(a.status, 200, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert!(v["projects"].is_array(), "{v}");
    println!("paired; its projects: {}", v["projects"].as_array().unwrap().len());
    let mut s = forward(&b, id, "GET", "/api/status", &[], b"");
    let mut body = String::new();
    s.body.read_to_string(&mut body).unwrap();
    let v: Value = serde_json::from_str(&body).unwrap();
    println!("its AIs installed: {}", v["ai"]["installed"]);
}

/// No code, against a real headless Fridae with nothing paired (by hand: `FRIDAE_LIVE_HOST=<ip> cargo test
/// live_asking -- --ignored --nocapture`): the first computer to ask is let in; a second one waits, is seen by the
/// first in the host's list, allowed by it through the paired connection, and then collects its own pairing.
#[test]
#[ignore]
fn live_asking_with_no_code() {
    let host = std::env::var("FRIDAE_LIVE_HOST").expect("FRIDAE_LIVE_HOST");
    let target: std::net::SocketAddr = format!("{host}:47529").parse().unwrap();
    let first = book("live-ask-1");
    let found = discover_on(&first, ME, "0.0.0.0:0", &[target], Duration::from_millis(1500));
    let f = found["found"].as_array().and_then(|l| l.first()).cloned().unwrap_or_else(|| panic!("not found: {found}"));
    let r = ask_to_pair(&first, &me(), &json!({"addr": f["addr"], "port": f["port"], "fp": f["fp"]}));
    assert_eq!(r["ok"], true, "the first to ask is let in: {r}");
    let id = f["id"].as_str().unwrap();
    println!("first: let in at once by {}", f["name"]);
    let second = book("live-ask-2");
    let w = ask_to_pair(&second, &json!({"id": "second-live-device", "name": "Second"}), &json!({"addr": f["addr"], "port": f["port"], "fp": f["fp"]}));
    assert_eq!(w["waiting"], true, "the second waits: {w}");
    assert_eq!(ask_wait(&second, &w)["waiting"], true);
    let mut a = forward(&first, id, "GET", "/api/remote/asks", &[], b"");
    let mut body = String::new();
    a.body.read_to_string(&mut body).unwrap();
    let asks: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    let req = asks.as_array().and_then(|l| l.iter().find(|x| x["name"] == "Second")).map(|x| x["req"].clone()).unwrap_or_else(|| panic!("the first sees it: {body}"));
    let heads = [("Content-Type".to_string(), "application/json".to_string())];
    let mut ok = forward(&first, id, "POST", "/api/remote/answer", &heads, json!({"req": req, "allow": true}).to_string().as_bytes());
    let mut body = String::new();
    ok.body.read_to_string(&mut body).unwrap();
    assert!(body.contains("\"ok\":true"), "allowed from the paired computer: {body}");
    let done = ask_wait(&second, &w);
    assert_eq!(done["ok"], true, "the second collects its pairing: {done}");
    println!("second: allowed from the first, then paired");
}

#[test]
fn parse_remote_cursors_handles_valid_malformed_zero_and_cap() {
    assert!(parse_remote_cursors(None).is_empty());
    assert!(parse_remote_cursors(Some("")).is_empty());
    let parsed = parse_remote_cursors(Some("m1:bootA:42,m2:bootB:7,bad,,m3::5,m4:b4:0,m5:b5:nope,:b6:9"));
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed.get("m1"), Some(&("bootA".to_string(), 42)));
    assert_eq!(parsed.get("m2"), Some(&("bootB".to_string(), 7)));

    let many = (1..=80).map(|i| format!("m{i}:b{i}:{i}")).collect::<Vec<_>>().join(",");
    let capped = parse_remote_cursors(Some(&many));
    assert_eq!(capped.len(), 64);
    assert!(capped.contains_key("m1"));
    assert!(capped.contains_key("m64"));
    assert!(!capped.contains_key("m65"));
}

#[test]
#[cfg(any(windows, unix))]
fn ensure_remote_followers_never_rehydrates_when_hydrate_existing_is_false() {
    let h = fake_host();
    h.state.lock().unwrap().token = Some("t-no-rehydrate".into());
    let test_id = format!("m-no-rehydrate-{}", random_hex(4));
    let mut m = saved(&test_id, "127.0.0.1", Some("t-no-rehydrate"));
    m.port = h.port;
    super::book().add(m);
    REMOTE_FOLLOWERS.lock().unwrap_or_else(|e| e.into_inner()).insert(test_id.clone(), Arc::new(AtomicBool::new(false)));

    let pending_false = ensure_remote_followers(1001, false, &HashMap::new());
    assert!(pending_false.is_empty());
    thread::sleep(Duration::from_millis(80));
    assert_eq!(h.state.lock().unwrap().events_requests, 0, "periodic sync must never re-fetch /api/events?after=0");

    let pending_true = ensure_remote_followers(1002, true, &HashMap::new());
    assert!(pending_true.contains(&test_id));
    for _ in 0..40 {
        if h.state.lock().unwrap().events_requests > 0 {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    assert!(h.state.lock().unwrap().events_requests >= 1, "initial connect must hydrate already-running follower once");

    REMOTE_FOLLOWERS.lock().unwrap_or_else(|e| e.into_inner()).remove(&test_id);
    super::book().change(|list| list.retain(|x| x.id != test_id));
}
