//! Remote control, the client side: the computers this one paired with, finding them on the network, pairing, and
//! passing the page's calls for one of them (`/m/<machine id>/...`) on to it.
//!
//! Every connection to another computer is TLS with that computer's own self-signed certificate. There is no
//! authority to vouch for it, so the certificate's fingerprint is learnt once, at pairing (where the pairing proof
//! and the host's confirmation tie it to the code the user typed, see `remote_common::proof`), and every later
//! connection must show the same
//! certificate before a single byte is sent. That is why this module speaks HTTP/1.1 itself over a plain
//! `native_tls` stream instead of using ureq: the check has to sit between the handshake and the request, and the
//! answer is passed back to the page as a stream (a video is never read whole).
//!
//! The token each host gave us is kept in `machines.json` encrypted, so the file alone is no use to anyone: on
//! Windows with DPAPI for the current user; on a Mac with a key of this computer's own (`token-key`, beside it,
//! readable only by this user), because a keychain item would make macOS ask for it again after every update of an
//! app signed as Fridae is (ad hoc, not with an Apple Developer ID).

use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpStream, ToSocketAddrs, UdpSocket},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, LazyLock, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use base64::{Engine, engine::general_purpose::STANDARD as B64};
use native_tls::{TlsConnector, TlsStream};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::remote_common::{self, DISCOVER_ASK, DISCOVER_PORT, LISTEN_PORT, same};

/// How long to wait for another computer to accept a connection.
const CONNECT_WAIT: Duration = Duration::from_secs(5);
/// How long one read of a forwarded answer's body may wait.
const READ_WAIT: Duration = Duration::from_secs(60);
/// How long a forwarded call may take to start its answer: a long git, GitHub or rebuild step on the other computer
/// takes minutes. The host waits as long for its own server (`remote_host::ANSWER_IDLE`).
const CALL_WAIT: Duration = Duration::from_secs(600);
/// The page's long wait for events (`/api/events?wait=20`) is answered within about 20 s: a little longer than that,
/// and the other computer has gone away (the page then marks it offline and tries again).
const EVENTS_WAIT: Duration = Duration::from_secs(90);
/// The whole of a small call (hello, pair, the background check), connecting included. Pairing's host works out the
/// slow proof inside it.
const QUICK_WAIT: Duration = Duration::from_secs(15);
/// The longest status, header or chunk-size line read from another computer, and the most header lines: a host
/// that never ends a line cannot fill this computer's memory.
const LINE_LIMIT: u64 = 8 * 1024;
const MAX_HEADERS: usize = 100;
/// The largest request body passed on, as the local server allows.
const BODY_LIMIT: u64 = 64_000_000;
/// How often every saved computer is asked whether it is there.
const CHECK_EVERY: Duration = Duration::from_secs(20);
/// How long finding waits for answers.
const FIND_WAIT: Duration = Duration::from_millis(1500);
/// How long a saved computer found at a new address has to show its certificate there before it is believed.
const PROVE_WAIT: Duration = Duration::from_secs(2);
/// Mixed into DPAPI's encryption so another program's DPAPI call cannot decrypt the tokens by accident.
#[cfg(windows)]
const DPAPI_SALT: &[u8] = b"fridae-remote-client-v1";

const BAD_REPLY: &str = "That computer's answer couldn't be read. Update Fridae on both computers.";
const UNREACHABLE: &str = "Couldn't reach that computer. Make sure Fridae is open there with Let my other computers connect on, that both are on the same network, and that the address is right.";

/// A computer this one paired with. `token` is None once the host has said we are no longer paired. `two_way`: it was
/// paired with a code, so it showed it is the computer the user meant, and only then is it offered a way back in
/// here (`offer_back`). One that let this one in without a code (any computer on the network can say yes), or one
/// saved before this was kept, never is.
pub struct Machine {
    pub id: String,
    pub name: String,
    pub addr: String,
    pub port: u16,
    pub fp: String,
    pub token: Option<String>,
    pub online: bool,
    pub last_seen: u64,
    pub two_way: bool,
}

impl Machine {
    /// What the page sees: everything but the token.
    fn public(&self) -> Value {
        json!({"id": self.id, "name": self.name, "addr": self.addr, "port": self.port, "fp": self.fp,
               "online": self.online, "last_seen": self.last_seen, "paired": self.token.is_some()})
    }
}

/// The saved computers and the file they live in.
pub struct Book {
    pub(crate) path: PathBuf,
    list: Mutex<Vec<Machine>>,
}

impl Book {
    pub fn open(path: &Path) -> Book {
        let saved: Value = fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let text = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
        let list = saved["machines"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|v| !text(v, "id").is_empty())
            .map(|v| Machine {
                id: text(v, "id"),
                name: text(v, "name"),
                addr: text(v, "addr"),
                port: v["port"].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(LISTEN_PORT),
                fp: text(v, "fp"),
                token: v["token"].as_str().and_then(|b| B64.decode(b).ok()).and_then(|b| unprotect(&b, &key_dir(path))).and_then(|b| String::from_utf8(b).ok()),
                online: false,
                last_seen: v["last_seen"].as_u64().unwrap_or(0),
                two_way: v["two_way"].as_bool().unwrap_or(false),
            })
            .collect();
        Book { path: path.to_path_buf(), list: Mutex::new(list) }
    }

    fn save(&self, list: &[Machine]) {
        let out: Vec<Value> = list
            .iter()
            .map(|m| {
                let token = m.token.as_ref().and_then(|t| protect(t.as_bytes(), &key_dir(&self.path))).map(|b| B64.encode(b));
                json!({"id": m.id, "name": m.name, "addr": m.addr, "port": m.port, "fp": m.fp, "token": token, "last_seen": m.last_seen, "two_way": m.two_way})
            })
            .collect();
        let _ = remote_common::write_private(&self.path, serde_json::to_string_pretty(&json!({"machines": out})).unwrap_or_default().as_bytes());
    }

    /// Change the saved computers and write them out.
    fn change(&self, f: impl FnOnce(&mut Vec<Machine>)) {
        let mut list = self.list.lock().unwrap();
        f(&mut list);
        self.save(&list);
    }

    /// Add a computer, replacing one with the same id. One paired with a code before stays so while it shows the same
    /// certificate (only that computer has its key).
    pub(crate) fn add(&self, mut m: Machine) {
        self.change(|list| {
            m.two_way |= list.iter().any(|x| x.id == m.id && x.two_way && same(&x.fp, &m.fp));
            list.retain(|x| x.id != m.id);
            list.push(m);
        });
    }

    /// Whether a computer was paired with a code (`Machine::two_way`).
    pub(crate) fn two_way(&self, id: &str) -> bool {
        self.list.lock().unwrap().iter().any(|m| m.id == id && m.two_way)
    }

    #[cfg(test)]
    pub(crate) fn find(&self, id: &str) -> Option<Value> {
        self.list.lock().unwrap().iter().find(|m| m.id == id).map(Machine::public)
    }

    #[cfg(test)]
    pub(crate) fn token_of(&self, id: &str) -> Option<String> {
        self.list.lock().unwrap().iter().find(|m| m.id == id).and_then(|m| m.token.clone())
    }

    /// Where and how to reach a computer: (addr, port, fingerprint, token).
    fn route(&self, id: &str) -> Option<(String, u16, String, Option<String>)> {
        self.list.lock().unwrap().iter().find(|m| m.id == id).map(|m| (m.addr.clone(), m.port, m.fp.clone(), m.token.clone()))
    }

    fn name_of(&self, id: &str) -> String {
        self.list.lock().unwrap().iter().find(|m| m.id == id).map(|m| m.name.clone()).unwrap_or_default()
    }

    /// The computers that are there, paired with a code (`Machine::two_way`) and still paired.
    fn online_two_way(&self) -> Vec<String> {
        self.list.lock().unwrap().iter().filter(|m| m.online && m.two_way && m.token.is_some()).map(|m| m.id.clone()).collect()
    }

    fn all(&self) -> Vec<Value> {
        self.list.lock().unwrap().iter().map(Machine::public).collect()
    }

    fn ids(&self) -> Vec<String> {
        self.list.lock().unwrap().iter().map(|m| m.id.clone()).collect()
    }

    /// Note whether a computer answered. Only written out when it changes something worth keeping: `last_seen`
    /// moves on every call, and the page calls often.
    fn seen(&self, id: &str, online: bool) {
        let mut list = self.list.lock().unwrap();
        let Some(m) = list.iter_mut().find(|m| m.id == id) else { return };
        m.online = online;
        if online {
            let now = unix_now();
            let worth = now.saturating_sub(m.last_seen) >= 60;
            m.last_seen = now;
            if worth {
                self.save(&list);
            }
        }
    }

    fn unpaired(&self, id: &str) {
        let mut drop_route = None;
        self.change(|list| {
            if let Some(m) = list.iter_mut().find(|m| m.id == id) {
                m.token = None;
                drop_route = Some((m.addr.clone(), m.port, m.fp.clone()));
            }
        });
        if let Some((addr, port, fp)) = drop_route {
            pool_evict(&addr, port, &fp);
        }
    }

    /// A computer renamed there: its hello says so, and it is kept here under that name.
    fn renamed(&self, id: &str, name: &str) {
        let name: String = name.chars().filter(|c| !c.is_control()).take(80).collect::<String>().trim().to_string();
        if name.is_empty() || self.name_of(id) == name {
            return;
        }
        self.change(|list| list.iter_mut().filter(|m| m.id == id).for_each(|m| m.name = name.clone()));
    }

    #[cfg(test)]
    pub(crate) fn set_name_of(&self, id: &str, name: &str) {
        self.change(|list| list.iter_mut().filter(|m| m.id == id).for_each(|m| m.name = name.into()));
    }

    #[cfg(test)]
    pub(crate) fn set_fp(&self, id: &str, fp: &str) {
        self.change(|list| list.iter_mut().filter(|m| m.id == id).for_each(|m| m.fp = fp.into()));
    }

    #[cfg(test)]
    pub(crate) fn set_port(&self, id: &str, port: u16) {
        self.change(|list| list.iter_mut().filter(|m| m.id == id).for_each(|m| m.port = port));
    }

    fn forget(&self, id: &str) {
        let mut drop_route = None;
        self.change(|list| {
            if let Some(m) = list.iter().find(|m| m.id == id) {
                drop_route = Some((m.addr.clone(), m.port, m.fp.clone()));
            }
            list.retain(|m| m.id != id);
        });
        if let Some((addr, port, fp)) = drop_route {
            pool_evict(&addr, port, &fp);
        }
    }
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// The app's saved computers. The first use also starts the check that asks each of them every 20 seconds
/// whether it is there; the page asks for the list as soon as it opens.
pub(crate) fn book() -> &'static Book {
    static BOOK: OnceLock<Book> = OnceLock::new();
    BOOK.get_or_init(|| {
        thread::spawn(|| {
            loop {
                let b = book();
                if !b.list.lock().unwrap().is_empty() {
                    check_all(b);
                    offer_all(b);
                }
                thread::sleep(CHECK_EVERY);
            }
        });
        Book::open(&remote_common::dir().join("machines.json"))
    })
}

// ---- DPAPI ----

#[cfg(windows)]
fn dpapi(data: &[u8], encrypt: bool) -> Option<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData},
    };
    let input = CRYPT_INTEGER_BLOB { cbData: u32::try_from(data.len()).ok()?, pbData: data.as_ptr().cast_mut() };
    let salt = CRYPT_INTEGER_BLOB { cbData: DPAPI_SALT.len() as u32, pbData: DPAPI_SALT.as_ptr().cast_mut() };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: the in-blobs point at live slices for the call; the out-blob is allocated by the system with
    // LocalAlloc, copied, then freed with LocalFree as the documentation asks.
    let ok = unsafe {
        if encrypt {
            CryptProtectData(&input, null(), &salt, null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        } else {
            CryptUnprotectData(&input, null_mut(), &salt, null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        }
    };
    if ok == 0 || out.pbData.is_null() {
        return None;
    }
    let bytes = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec();
    unsafe { LocalFree(out.pbData.cast()) };
    Some(bytes)
}

#[cfg(windows)]
fn protect(plain: &[u8], _dir: &Path) -> Option<Vec<u8>> {
    dpapi(plain, true)
}

#[cfg(windows)]
fn unprotect(blob: &[u8], _dir: &Path) -> Option<Vec<u8>> {
    dpapi(blob, false)
}

/// The folder the saved computers' file is in: on a Mac their key is kept there too.
fn key_dir(book: &Path) -> PathBuf {
    book.parent().map(Path::to_path_buf).unwrap_or_default()
}

// ---- a Mac's own key for the tokens ----

/// On a Mac a token is sealed with a key of this computer's own: 32 random bytes in `token-key` (made on the first
/// pairing, readable only by this user). Sealing is HMAC-SHA256 used as a stream cipher (counter mode) with an
/// HMAC-SHA256 tag over the nonce and the sealed bytes (encrypt-then-MAC), each with its own key drawn from the kept
/// one. A sealed token is `nonce (16) | sealed bytes | tag (32)`; one whose tag does not check is treated as no token.
#[cfg(unix)]
mod sealed {
    use std::{fs, io, path::Path};

    use crate::remote_common::{self as rc, hmac_sha256};

    const KEY_FILE: &str = "token-key";
    const NONCE: usize = 16;
    const TAG: usize = 32;

    /// The kept key, made when there is none and `make` is set. A key file of the wrong size is never replaced: the
    /// tokens sealed with it would be lost.
    fn key(dir: &Path, make: bool) -> Option<[u8; 32]> {
        let file = dir.join(KEY_FILE);
        match fs::read(&file) {
            Ok(b) => b.try_into().ok(),
            Err(e) if e.kind() == io::ErrorKind::NotFound && make => {
                let mut k = [0u8; 32];
                rc::random(&mut k);
                // made once: when another thread made one first, that key is the one (a second would lose the
                // tokens sealed with the first)
                match rc::write_private_new(&file, &k) {
                    Ok(()) => Some(k),
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => fs::read(&file).ok()?.try_into().ok(),
                    Err(_) => None,
                }
            }
            Err(_) => None,
        }
    }

    fn keys(key: &[u8; 32]) -> ([u8; 32], [u8; 32]) {
        (hmac_sha256(key, b"fridae-remote-token-v1|seal"), hmac_sha256(key, b"fridae-remote-token-v1|check"))
    }

    fn stream(seal_key: &[u8; 32], nonce: &[u8], data: &mut [u8]) {
        for (n, block) in data.chunks_mut(32).enumerate() {
            let mut msg = nonce.to_vec();
            msg.extend_from_slice(&(n as u64).to_be_bytes());
            for (b, k) in block.iter_mut().zip(hmac_sha256(seal_key, &msg)) {
                *b ^= k;
            }
        }
    }

    pub fn seal(plain: &[u8], dir: &Path) -> Option<Vec<u8>> {
        let (seal_key, check_key) = keys(&key(dir, true)?);
        let mut out = vec![0u8; NONCE];
        rc::random(&mut out);
        let mut body = plain.to_vec();
        stream(&seal_key, &out, &mut body);
        out.extend_from_slice(&body);
        let tag = hmac_sha256(&check_key, &out);
        out.extend_from_slice(&tag);
        Some(out)
    }

    pub fn open(blob: &[u8], dir: &Path) -> Option<Vec<u8>> {
        if blob.len() < NONCE + TAG {
            return None;
        }
        let (seal_key, check_key) = keys(&key(dir, false)?);
        let (head, tag) = blob.split_at(blob.len() - TAG);
        // compared in time that does not depend on where they differ
        if hmac_sha256(&check_key, head).iter().zip(tag).fold(0u8, |d, (a, b)| d | (a ^ b)) != 0 {
            return None;
        }
        let mut body = head[NONCE..].to_vec();
        stream(&seal_key, &head[..NONCE], &mut body);
        Some(body)
    }
}

#[cfg(unix)]
fn protect(plain: &[u8], dir: &Path) -> Option<Vec<u8>> {
    sealed::seal(plain, dir)
}

#[cfg(unix)]
fn unprotect(blob: &[u8], dir: &Path) -> Option<Vec<u8>> {
    sealed::open(blob, dir)
}

/// Elsewhere there is nothing to keep a token safe with, so none is kept (pairing says `remote_common::NOT_HERE`).
#[cfg(not(any(windows, unix)))]
fn protect(_plain: &[u8], _dir: &Path) -> Option<Vec<u8>> {
    None
}

#[cfg(not(any(windows, unix)))]
fn unprotect(_blob: &[u8], _dir: &Path) -> Option<Vec<u8>> {
    None
}

// ---- the pinned connection and a small HTTP/1.1 client ----

/// Why a call to another computer did not get an answer.
#[derive(Debug, PartialEq)]
enum Fail {
    /// It could not be reached, or the connection broke.
    Offline,
    /// It answered with a certificate other than the one pinned.
    Changed,
    /// It took the call but did not start its answer in time.
    Slow,
}

/// The connection under TLS, with an overall deadline: each read and write may wait only until `end`, so a host
/// that sends one byte at a time cannot hold a call open for ever. `end` is None while a forwarded answer's body
/// streams (a video takes as long as it takes, but each read still has `READ_WAIT`).
struct Timed {
    tcp: TcpStream,
    end: Option<Instant>,
}

impl Timed {
    fn wait(&self) -> io::Result<Duration> {
        let Some(end) = self.end else { return Ok(READ_WAIT) };
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() { Err(io::ErrorKind::TimedOut.into()) } else { Ok(left) }
    }
}

impl Read for Timed {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.tcp.set_read_timeout(Some(self.wait()?))?;
        self.tcp.read(buf)
    }
}

impl Write for Timed {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.tcp.set_write_timeout(Some(self.wait()?))?;
        self.tcp.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.tcp.flush()
    }
}

/// One line (status, header, chunk size), at most `LINE_LIMIT` bytes, without its line ending.
fn read_line<R: BufRead>(r: &mut R) -> io::Result<String> {
    let mut raw = Vec::new();
    r.take(LINE_LIMIT).read_until(b'\n', &mut raw)?;
    match raw.last() {
        Some(b'\n') => Ok(String::from_utf8_lossy(&raw).trim_end().to_string()),
        None => Err(io::ErrorKind::UnexpectedEof.into()),
        Some(_) => Err(io::ErrorKind::InvalidData.into()),
    }
}

fn fingerprint(tls: &TlsStream<Timed>) -> Option<String> {
    let der = tls.peer_certificate().ok()??.to_der().ok()?;
    Some(remote_common::hex(&Sha256::digest(der)))
}

/// Open TLS to `addr:port`. With `pin`, the certificate must be that one; without (only while pairing), whatever
/// it shows is returned for the caller to check. Nothing is written before this returns.
/// The handshake is inside the deadline `end` too.
fn connect(addr: &str, port: u16, pin: Option<&str>, end: Instant) -> Result<(TlsStream<Timed>, String), Fail> {
    let wait = CONNECT_WAIT.min(end.saturating_duration_since(Instant::now())).max(Duration::from_millis(1));
    let tcp = (addr, port)
        .to_socket_addrs()
        .map_err(|_| Fail::Offline)?
        .find_map(|a| TcpStream::connect_timeout(&a, wait).ok())
        .ok_or(Fail::Offline)?;
    // a self-signed certificate on an address no authority knows: the pin below is the check instead
    let connector = TlsConnector::builder().danger_accept_invalid_certs(true).danger_accept_invalid_hostnames(true).build().map_err(|_| Fail::Offline)?;
    let tls = connector.connect(addr, Timed { tcp, end: Some(end) }).map_err(|_| Fail::Offline)?;
    let fp = fingerprint(&tls).ok_or(Fail::Offline)?;
    match pin {
        Some(p) if !same(&fp, &p.to_ascii_lowercase()) => Err(Fail::Changed),
        _ => Ok((tls, fp)),
    }
}

/// An answer from another computer, its body still on the wire.
pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Box<dyn Read + Send>,
    pub len: Option<u64>,
}

impl Answer {
    fn json(status: u16, v: Value) -> Answer {
        let b = v.to_string().into_bytes();
        let len = b.len() as u64;
        Answer { status, headers: vec![("Content-Type".into(), "application/json".into())], body: Box::new(io::Cursor::new(b)), len: Some(len) }
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

const POOL_IDLE_TTL: Duration = Duration::from_secs(60);
const POOL_MAX_PER_HOST: usize = 8;
const REDISCOVER_COOLDOWN: Duration = Duration::from_secs(45);

type PoolKey = (String, u16, String);
static TLS_POOL: LazyLock<Mutex<HashMap<PoolKey, Vec<(BufReader<TlsStream<Timed>>, Instant)>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static LAST_REDISCOVER: Mutex<Option<Instant>> = Mutex::new(None);

fn pool_take(key: &PoolKey) -> Option<BufReader<TlsStream<Timed>>> {
    let mut pool = TLS_POOL.lock().unwrap_or_else(|e| e.into_inner());
    let list = pool.get_mut(key)?;
    let now = Instant::now();
    list.retain(|(_, at)| now.saturating_duration_since(*at) < POOL_IDLE_TTL);
    let item = list.pop().map(|(r, _)| r);
    if list.is_empty() {
        pool.remove(key);
    }
    item
}

fn pool_put(key: PoolKey, mut r: BufReader<TlsStream<Timed>>) {
    if !r.buffer().is_empty() {
        return;
    }
    r.get_mut().get_mut().end = None;
    let mut pool = TLS_POOL.lock().unwrap_or_else(|e| e.into_inner());
    let list = pool.entry(key).or_default();
    let now = Instant::now();
    list.retain(|(_, at)| now.saturating_duration_since(*at) < POOL_IDLE_TTL);
    if list.len() < POOL_MAX_PER_HOST {
        list.push((r, now));
    }
}

fn pool_evict(addr: &str, port: u16, fp: &str) {
    let key = (addr.to_string(), port, fp.to_ascii_lowercase());
    TLS_POOL.lock().unwrap_or_else(|e| e.into_inner()).remove(&key);
}

#[cfg(test)]
pub(crate) fn pool_len_for_test(addr: &str, port: u16, fp: &str) -> usize {
    let key = (addr.to_string(), port, fp.to_ascii_lowercase());
    TLS_POOL.lock().unwrap_or_else(|e| e.into_inner()).get(&key).map_or(0, Vec::len)
}

/// Fixed-length response reader that returns its TLS stream to `TLS_POOL` once all `left` bytes have been read.
struct PooledTake {
    inner: Option<BufReader<TlsStream<Timed>>>,
    left: u64,
    key: Option<PoolKey>,
}

impl PooledTake {
    fn finish(&mut self) {
        if self.left == 0
            && let (Some(key), Some(r)) = (self.key.take(), self.inner.take())
        {
            pool_put(key, r);
        }
    }
}

impl Read for PooledTake {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.left == 0 {
            self.finish();
            return Ok(0);
        }
        let Some(inner) = self.inner.as_mut() else { return Ok(0) };
        let want = buf.len().min(usize::try_from(self.left).unwrap_or(usize::MAX));
        let n = inner.read(&mut buf[..want])?;
        if n == 0 {
            self.key = None;
            self.inner = None;
            return Ok(0);
        }
        self.left -= n as u64;
        if self.left == 0 {
            self.finish();
        }
        Ok(n)
    }
}

impl Drop for PooledTake {
    fn drop(&mut self) {
        self.finish();
    }
}

/// A body sent with `Transfer-Encoding: chunked`, read back as plain bytes.
struct Chunked<R> {
    inner: Option<R>,
    left: u64,
    done: bool,
    on_done: Option<Box<dyn FnOnce(R) + Send>>,
}

impl<R> Chunked<R> {
    fn finish(&mut self) {
        if self.done
            && let (Some(cb), Some(inner)) = (self.on_done.take(), self.inner.take())
        {
            cb(inner);
        }
    }
}

impl<R: BufRead> Chunked<R> {
    fn line(&mut self) -> io::Result<String> {
        let inner = self.inner.as_mut().ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;
        read_line(inner)
    }
}

impl<R: BufRead> Read for Chunked<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.done || buf.is_empty() {
            self.finish();
            return Ok(0);
        }
        if self.left == 0 {
            let size = self.line()?;
            let size = size.split(';').next().unwrap_or("").trim();
            self.left = u64::from_str_radix(size, 16).map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?;
            if self.left == 0 {
                // the trailer, if any, up to its empty line
                let mut lines = 0;
                while !self.line()?.is_empty() {
                    lines += 1;
                    if lines > MAX_HEADERS {
                        return Err(io::ErrorKind::InvalidData.into());
                    }
                }
                self.done = true;
                self.finish();
                return Ok(0);
            }
        }
        let want = buf.len().min(usize::try_from(self.left).unwrap_or(usize::MAX));
        let inner = self.inner.as_mut().ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;
        let n = inner.read(&mut buf[..want])?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.left -= n as u64;
        if self.left == 0 {
            self.line()?; // the CRLF after each chunk
        }
        Ok(n)
    }
}

impl<R> Drop for Chunked<R> {
    fn drop(&mut self) {
        self.finish();
    }
}

/// One request over a pinned connection (reusing a pooled keep-alive TLS socket when `pin` is set, falling back once
/// to a fresh connection if the pooled socket was closed by the host).
#[allow(clippy::too_many_arguments)]
fn request(addr: &str, port: u16, pin: Option<&str>, method: &str, target: &str, headers: &[(String, String)], body: &[u8], wait: Duration, whole: bool) -> Result<(Answer, String), Fail> {
    let host = if addr.contains(':') { format!("[{addr}]:{port}") } else { format!("{addr}:{port}") };
    let conn_hdr = if pin.is_some() { "keep-alive" } else { "close" };
    let mut head = format!("{method} {target} HTTP/1.1\r\nHost: {host}\r\nConnection: {conn_hdr}\r\n");
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if !body.is_empty() || !matches!(method, "GET" | "HEAD") {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");

    let pool_key = pin.map(|p| (addr.to_string(), port, p.to_ascii_lowercase()));
    let end = Instant::now() + wait;

    // Allow pooled TLS sockets for idempotent reads and explicit idempotent POSTs (e.g. receipt-guarded sends).
    let target_path = target.split('?').next().unwrap_or(target);
    let safe_post = method == "POST"
        && (target_path == "/api/open-chat"
            || target_path == "/api/usage"
            || (target_path == "/api/send" && body.windows(9).any(|w| w == b"\"receipt\"")));
    let again_ok = matches!(method, "GET" | "HEAD") || safe_post;
    let (mut r, fp) = if again_ok
        && let Some(ref key) = pool_key
        && let Some(mut pooled) = pool_take(key)
    {
        pooled.get_mut().get_mut().end = Some(end);
        let sent = pooled
            .get_mut()
            .write_all(head.as_bytes())
            .and_then(|_| pooled.get_mut().write_all(body))
            .and_then(|_| pooled.get_mut().flush());
        let first_byte = sent.and_then(|_| pooled.fill_buf().map(|b| !b.is_empty()));
        match first_byte {
            Ok(true) => (pooled, key.2.clone()),
            // the host took the call and is still at it: never sent again, whatever it is
            Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => return Err(Fail::Slow),
            _ => {
                // stale pooled connection: transparently retry once on a fresh TLS connection
                drop(pooled);
                let (mut tls, fp) = connect(addr, port, pin, Instant::now() + wait)?;
                tls.write_all(head.as_bytes()).and_then(|_| tls.write_all(body)).and_then(|_| tls.flush()).map_err(|_| Fail::Offline)?;
                let mut fresh = BufReader::new(tls);
                match fresh.fill_buf() {
                    Ok(b) if !b.is_empty() => {}
                    Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => return Err(Fail::Slow),
                    _ => return Err(Fail::Offline),
                }
                (fresh, fp)
            }
        }
    } else {
        let (mut tls, fp) = connect(addr, port, pin, end)?;
        tls.write_all(head.as_bytes()).and_then(|_| tls.write_all(body)).and_then(|_| tls.flush()).map_err(|_| Fail::Offline)?;
        let mut fresh = BufReader::new(tls);
        // nothing at all by the deadline: the other computer took the call and is still at it
        match fresh.fill_buf() {
            Ok(b) if !b.is_empty() => {}
            Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => return Err(Fail::Slow),
            _ => return Err(Fail::Offline),
        }
        (fresh, fp)
    };

    let line = read_line(&mut r).map_err(|_| Fail::Offline)?;
    let status: u16 = line.split_whitespace().nth(1).and_then(|s| s.parse().ok()).ok_or(Fail::Offline)?;
    let mut heads = Vec::new();
    loop {
        let h = read_line(&mut r).map_err(|_| Fail::Offline)?;
        if h.is_empty() {
            break;
        }
        if heads.len() >= MAX_HEADERS {
            return Err(Fail::Offline);
        }
        if let Some((k, v)) = h.split_once(':') {
            heads.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    if !whole {
        r.get_mut().get_mut().end = None;
    }
    let host_close = heads.iter().any(|(k, v)| k.eq_ignore_ascii_case("Connection") && v.split(',').any(|t| t.trim().eq_ignore_ascii_case("close")));
    let reuse_key = pool_key.filter(|_| !host_close);
    let mut answer = Answer { status, headers: heads, body: Box::new(io::empty()), len: Some(0) };
    let chunked = answer.header("Transfer-Encoding").is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
    let length = answer.header("Content-Length").and_then(|v| v.parse::<u64>().ok());
    if method == "HEAD" || status == 204 || status == 304 || (100..200).contains(&status) {
        if let Some(key) = reuse_key {
            pool_put(key, r);
        }
    } else if chunked {
        let on_done: Option<Box<dyn FnOnce(BufReader<TlsStream<Timed>>) + Send>> = reuse_key.map(|key| {
            let f: Box<dyn FnOnce(BufReader<TlsStream<Timed>>) + Send> = Box::new(move |stream| pool_put(key, stream));
            f
        });
        answer.body = Box::new(Chunked { inner: Some(r), left: 0, done: false, on_done });
        answer.len = None;
    } else if let Some(n) = length {
        if n == 0 {
            if let Some(key) = reuse_key {
                pool_put(key, r);
            }
            answer.body = Box::new(io::empty());
        } else {
            answer.body = Box::new(PooledTake { inner: Some(r), left: n, key: reuse_key });
        }
        answer.len = Some(n);
    } else {
        // neither: the body runs until the host closes the connection
        answer.body = Box::new(r);
        answer.len = None;
    }
    Ok((answer, fp))
}

/// A small JSON call (hello, pair, the check): the answer's status and body, all within `wait`.
fn call_json(addr: &str, port: u16, pin: Option<&str>, method: &str, path: &str, body: Option<&Value>, wait: Duration) -> Result<(u16, Value, String), Fail> {
    let raw = body.map(|b| b.to_string().into_bytes()).unwrap_or_default();
    let heads = if body.is_some() { vec![("Content-Type".to_string(), "application/json".to_string())] } else { vec![] };
    let (answer, fp) = request(addr, port, pin, method, path, &heads, &raw, wait, true)?;
    let mut text = Vec::new();
    answer.body.take(1_000_000).read_to_end(&mut text).map_err(|_| Fail::Offline)?;
    Ok((answer.status, serde_json::from_slice(&text).unwrap_or_default(), fp))
}

// ---- pairing ----

/// `addr` as typed: a name or IP, maybe with `:port` (only when no port was given, and not an IPv6 address).
fn address(addr: &str, port: Option<u16>) -> (String, u16) {
    let addr = addr.trim().trim_start_matches('[').trim_end_matches(']');
    if port.is_none()
        && addr.matches(':').count() == 1
        && let Some((a, p)) = addr.split_once(':')
        && let Ok(p) = p.parse()
    {
        return (a.to_string(), p);
    }
    (addr.to_string(), port.unwrap_or(LISTEN_PORT))
}

fn failed(why: &str) -> Value {
    json!({"ok": false, "error": why})
}

/// POST /api/remote/pair `{addr, port?, code, fp?}`: connect, check the certificate against the one found (if
/// any), say hello, send the proof, check the host's confirmation, and save the computer with the token it gives.
pub fn pair_with(book: &Book, me: &Value, body: &Value) -> Value {
    if !remote_common::SUPPORTED {
        return failed(remote_common::NOT_HERE);
    }
    let code = remote_common::normal_code(body["code"].as_str().unwrap_or(""));
    let port = body["port"].as_u64().and_then(|p| u16::try_from(p).ok()).filter(|p| *p > 0);
    let (addr, port) = address(body["addr"].as_str().unwrap_or(""), port);
    if addr.is_empty() {
        return failed("Type the other computer's name or address.");
    }
    if code.is_empty() {
        return failed("Type the pairing code shown on the other computer.");
    }
    // a computer from finding has told us its certificate: hold it to that before sending anything. Only one typed
    // in by address is met without a pin, and the proof below ties the certificate it shows to the code.
    let found = body["fp"].as_str().filter(|f| !f.is_empty());
    let (status, hello, fp) = match call_json(&addr, port, found, "GET", "/remote/hello", None, QUICK_WAIT) {
        Ok(h) => h,
        Err(Fail::Changed) => return failed("That computer's identity didn't match the one found. Try finding it again."),
        Err(_) => return failed(UNREACHABLE),
    };
    let host_id = hello["id"].as_str().unwrap_or("").to_string();
    if status != 200 || hello["fridae"] != 1 || host_id.is_empty() {
        return failed("That address doesn't answer like Fridae.");
    }
    if hello["pairing"] == false {
        return failed("That computer isn't showing a pairing code. Make a new code in its Settings.");
    }
    let my_id = me["id"].as_str().unwrap_or("");
    let proof = remote_common::proof(&code, &fp, my_id);
    let ask = json!({"device_id": my_id, "device_name": me["name"], "proof": proof.client});
    // pinned to the certificate the proof was made for: a different one now means someone sits in between
    let answer = match call_json(&addr, port, Some(&fp), "POST", "/remote/pair", Some(&ask), QUICK_WAIT) {
        Ok((_, v, _)) => v,
        Err(Fail::Changed) => return failed("That computer's identity changed while pairing. Try again."),
        Err(_) => return failed(UNREACHABLE),
    };
    let token = answer["token"].as_str().unwrap_or("");
    if answer["ok"] != true || token.is_empty() {
        return failed(answer["error"].as_str().unwrap_or("That computer didn't accept the pairing. Try a new code."));
    }
    // the host shows it knows the code too: a computer that only says yes is never saved
    if !same(answer["confirm"].as_str().unwrap_or(""), &proof.confirm(token)) {
        return failed("That computer couldn't show it knows the code, so it wasn't paired. Make sure it's your own computer, then make a new code there and try again.");
    }
    keep(book, &host_id, hello["name"].as_str().unwrap_or(""), addr, port, fp, token, true)
}

/// A computer just paired with, saved with its token (sealed: `protect`), as the page shows it. `two_way`: paired
/// with a code (`Machine::two_way`).
#[allow(clippy::too_many_arguments)]
fn keep(book: &Book, host_id: &str, name: &str, addr: String, port: u16, fp: String, token: &str, two_way: bool) -> Value {
    if protect(token.as_bytes(), &key_dir(&book.path)).is_none() {
        return failed("Couldn't save that computer safely on this one.");
    }
    let m = Machine {
        id: host_id.to_string(),
        name: Some(name).filter(|n| !n.trim().is_empty()).unwrap_or("Other computer").to_string(),
        addr,
        port,
        fp,
        token: Some(token.to_string()),
        online: true,
        last_seen: unix_now(),
        two_way,
    };
    let shown = m.public();
    book.add(m);
    json!({"ok": true, "machine": shown})
}

// ---- pairing without a code ----

/// POST /api/remote/ask `{addr, port?, fp?}`: ask a computer found on the network to let this one connect, with no
/// code. Its certificate is the one it showed when found (`fp`), or, typed in by address, the one it shows now, and
/// every later call is pinned to it. Either it lets this one in at once (a headless computer that has no paired
/// computer yet: `{ok, machine}`), or the request waits for its user, or a computer paired with it, to allow it:
/// `{waiting, req, key, ...}`, which the page hands to `ask_wait` until there is an answer.
pub fn ask_to_pair(book: &Book, me: &Value, body: &Value) -> Value {
    if !remote_common::SUPPORTED {
        return failed(remote_common::NOT_HERE);
    }
    let port = body["port"].as_u64().and_then(|p| u16::try_from(p).ok()).filter(|p| *p > 0);
    let (addr, port) = address(body["addr"].as_str().unwrap_or(""), port);
    if addr.is_empty() {
        return failed("Type the other computer's name or address.");
    }
    let found = body["fp"].as_str().filter(|f| !f.is_empty());
    let (status, hello, fp) = match call_json(&addr, port, found, "GET", "/remote/hello", None, QUICK_WAIT) {
        Ok(h) => h,
        Err(Fail::Changed) => return failed("That computer's identity didn't match the one found. Try finding it again."),
        Err(_) => return failed(UNREACHABLE),
    };
    let host_id = hello["id"].as_str().unwrap_or("").to_string();
    if status != 200 || hello["fridae"] != 1 || host_id.is_empty() {
        return failed("That address doesn't answer like Fridae.");
    }
    let name = hello["name"].as_str().unwrap_or("").to_string();
    let ask = json!({"device_id": me["id"], "device_name": me["name"]});
    let answer = match call_json(&addr, port, Some(&fp), "POST", "/remote/ask", Some(&ask), QUICK_WAIT) {
        Ok((404, _, _)) => return failed("That computer has an older Fridae that needs a pairing code. Update it, or press Use a code."),
        Ok((_, v, _)) => v,
        Err(Fail::Changed) => return failed("That computer's identity changed while asking. Try again."),
        Err(_) => return failed(UNREACHABLE),
    };
    if answer["ok"] == true {
        return match answer["token"].as_str().filter(|t| !t.is_empty()) {
            Some(token) => keep(book, &host_id, &name, addr, port, fp, token, false),
            None => failed("That computer didn't accept the pairing."),
        };
    }
    if answer["waiting"] != true {
        return failed(answer["error"].as_str().unwrap_or("That computer didn't accept the pairing."));
    }
    json!({"ok": false, "waiting": true, "addr": addr, "port": port, "fp": fp, "host_id": host_id, "name": name, "req": answer["req"], "key": answer["key"], "life": answer["life"]})
}

/// POST /api/remote/ask-wait: what `ask_to_pair` handed back, asked again: `{waiting}` until that computer answers,
/// then `{ok, machine}` (allowed) or `{ok: false, error}`.
pub fn ask_wait(book: &Book, body: &Value) -> Value {
    let text = |k: &str| body[k].as_str().unwrap_or("").to_string();
    let port = body["port"].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(remote_common::LISTEN_PORT);
    let (addr, fp, name) = (text("addr"), text("fp"), text("name"));
    if addr.is_empty() || fp.is_empty() || text("host_id").is_empty() {
        return failed(BAD_REPLY);
    }
    let shown = if name.trim().is_empty() { "That computer".to_string() } else { name.clone() };
    let v = match call_json(&addr, port, Some(&fp), "POST", "/remote/ask/wait", Some(&json!({"req": text("req"), "key": text("key")})), QUICK_WAIT) {
        Ok((_, v, _)) => v,
        Err(Fail::Changed) => return failed("That computer's identity changed while asking. Try again."),
        Err(_) => return json!({"ok": false, "waiting": true, "unreachable": true}),
    };
    match v["state"].as_str().unwrap_or("") {
        "waiting" => json!({"ok": false, "waiting": true}),
        "allowed" => match v["token"].as_str().filter(|t| !t.is_empty()) {
            Some(token) => keep(book, &text("host_id"), &name, addr, port, fp, token, false),
            None => failed(BAD_REPLY),
        },
        "refused" => failed(&format!("{shown} didn't allow this computer to connect.")),
        _ => failed(&format!("Nobody answered on {shown} in time. Ask again.")),
    }
}

// ---- pairing both ways ----

/// A paired computer offers to be reached in turn (`/remote/offer` on this computer's host): it is saved as a
/// computer this one paired with, with the token it gave, at the address its offer came from. It can reach this one
/// already, so it is never offered a way in back (`two_way` stays as it was for a computer saved before).
pub fn take_offer(book: &Book, o: &crate::remote_host::Offer) -> bool {
    if protect(o.token.as_bytes(), &key_dir(&book.path)).is_none() {
        return false;
    }
    book.add(Machine {
        id: o.id.clone(),
        name: if o.name.is_empty() { "Other computer".into() } else { o.name.clone() },
        addr: o.addr.clone(),
        port: o.port,
        fp: o.fp.clone(),
        token: Some(o.token.clone()),
        online: true,
        last_seen: unix_now(),
        two_way: false,
    });
    true
}

/// Pairing both ways: pairing once is enough for each computer to see the other's chats. A computer this one paired
/// with is offered a token for this one's host (`mint`: its port, certificate and the token, or None when that
/// computer can reach this one already or network access is off here); an offer it didn't take is taken back
/// (`withdraw`), to be made again at the next check. `me_name`: this computer's name, as it is shown there. Only a
/// computer paired with a code is ever offered one (`Machine::two_way`): nothing else shows it is the user's own.
pub(crate) fn offer_back(book: &Book, id: &str, me_name: &str, mint: impl Fn(&str, &str) -> Option<(u16, String, String)>, withdraw: impl Fn(&str)) -> bool {
    if !book.two_way(id) {
        return false;
    }
    let Some((addr, port, fp, Some(token))) = book.route(id) else { return false };
    let Some((my_port, my_fp, give)) = mint(id, &book.name_of(id)) else { return false };
    let body = json!({"name": me_name, "port": my_port, "fp": my_fp, "token": give}).to_string();
    let heads = [("Authorization".to_string(), format!("Bearer {token}")), ("Content-Type".to_string(), "application/json".to_string())];
    let took = match request(&addr, port, Some(&fp), "POST", "/remote/offer", &heads, body.as_bytes(), QUICK_WAIT, true) {
        Ok((a, _)) => {
            let mut text = Vec::new();
            a.status == 200 && a.body.take(64 * 1024).read_to_end(&mut text).is_ok() && serde_json::from_slice::<Value>(&text).is_ok_and(|v| v["ok"] == true)
        }
        Err(_) => false,
    };
    if !took {
        withdraw(id);
    }
    took
}

/// Every computer paired with a code that is there is offered this one in turn (`offer_back`), with this app's own
/// host.
fn offer_all(book: &Book) {
    let me = remote_common::identity();
    for id in book.online_two_way() {
        offer_back(book, &id, me["name"].as_str().unwrap_or(""), crate::remote_host::offer_for, crate::remote_host::withdraw);
    }
}

// ---- forwarding ----

/// The query without the page token `t`, which never leaves this computer.
pub fn without_token(query: &str) -> String {
    query.split('&').filter(|kv| !kv.is_empty() && *kv != "t" && !kv.starts_with("t=")).collect::<Vec<_>>().join("&")
}

/// `/m/<id>/<rest>?<query>` → (id, `/<rest>?<query>`), the query as the page sent it.
pub fn split_m(url: &str) -> Option<(String, String)> {
    let after = url.strip_prefix("/m/")?;
    let (path, query) = after.split_once('?').map_or((after, None), |(p, q)| (p, Some(q)));
    let (id, rest) = path.split_once('/').unwrap_or((path, ""));
    if id.is_empty() {
        return None;
    }
    Some((id.to_string(), format!("/{rest}{}", query.map(|q| format!("?{q}")).unwrap_or_default())))
}

/// The page's headers that mean something to the host; nothing else (the page token above all) is passed on.
const PASSED_ON: [&str; 4] = ["Content-Type", "Range", "If-Range", "Accept"];

/// Types a browser would run script from if shown as a page.
const SCRIPTABLE: [&str; 8] = ["text/html", "application/xhtml+xml", "image/svg+xml", "text/javascript", "application/javascript", "text/xml", "application/xml", "text/ecmascript"];

/// The only headers of a host's answer that are passed back to the page (with the type as `defused` leaves it); the
/// length and chunking are the local server's own. Cookies, redirects, `Refresh`, `Clear-Site-Data` and the rest
/// would act on this computer's own page address, so they never come back.
const PASSED_BACK: [&str; 6] = ["Content-Type", "Content-Range", "Accept-Ranges", "Cache-Control", "ETag", "Last-Modified"];

/// A host's answer, made harmless to show. The page only ever needs JSON, pictures, video and attachments from
/// another computer, and an answer is served on this computer's own page address: a host that had been taken over
/// must not be able to send a page whose script then drives this computer's local API. So anything that could run
/// script is served as plain text, an answer with no type as bytes, and every answer is sandboxed and never
/// sniffed into something else. Only the headers in `PASSED_BACK` stay, and a redirect is refused: the browser would
/// follow it on this computer's own address, with the page's token.
fn defused(mut answer: Answer) -> Answer {
    if (300..400).contains(&answer.status) && answer.status != 304 {
        return Answer::json(502, json!({"error": "refused a redirect"}));
    }
    answer.headers.retain(|(k, _)| PASSED_BACK.iter().any(|p| p.eq_ignore_ascii_case(k)));
    // one type only: with two, the one looked at here might not be the one the browser goes by
    let types: Vec<String> = answer.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("Content-Type")).map(|(_, v)| v.clone()).collect();
    // and one plain `type/subtype` (with no comma: a browser may read `image/png, text/html` as two, and go by the last),
    // passed on as only that
    let plain = |t: &str| t.split_once('/').is_some_and(|(a, b)| [a, b].iter().all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_alphanumeric() || b"!#$&^_.+-".contains(&c))));
    let given = match types.as_slice() {
        [one] if !one.contains(',') => Some(one.split(';').next().unwrap_or("").trim().to_ascii_lowercase()).filter(|t| plain(t)),
        _ => None,
    };
    let shown = match given {
        None => "application/octet-stream".to_string(),
        Some(t) if SCRIPTABLE.contains(&t.as_str()) || t.ends_with("+xml") || t.contains("script") => "text/plain; charset=utf-8".to_string(),
        Some(t) => t,
    };
    answer.headers.retain(|(k, _)| !k.eq_ignore_ascii_case("Content-Type"));
    answer.headers.push(("Content-Type".into(), shown));
    answer.headers.push(("Content-Security-Policy".into(), "sandbox".into()));
    answer.headers.push(("X-Content-Type-Options".into(), "nosniff".into()));
    answer
}

/// Pass one call to a saved computer: `target` is its path and the page's query (the page token is taken out here).
pub fn forward(book: &Book, id: &str, method: &str, target: &str, headers: &[(String, String)], body: &[u8]) -> Answer {
    forward_within(book, id, method, target, headers, body, wait_for(target))
}

/// How long a call may take to start its answer: the long wait for events a little longer than it asks for, anything
/// else minutes.
pub(crate) fn wait_for(target: &str) -> Duration {
    if target.split('?').next() == Some("/api/events") { EVENTS_WAIT } else { CALL_WAIT }
}

/// `forward` with the time the answer has to start in.
#[allow(clippy::too_many_arguments)]
pub(crate) fn forward_within(book: &Book, id: &str, method: &str, target: &str, headers: &[(String, String)], body: &[u8], wait: Duration) -> Answer {
    let Some((addr, port, fp, token)) = book.route(id) else { return Answer::json(404, json!({"error": "unknown computer"})) };
    let Some(token) = token else { return Answer::json(401, json!({"error": "not paired"})) };
    let target = match target.split_once('?') {
        Some((p, q)) if !without_token(q).is_empty() => format!("{p}?{}", without_token(q)),
        Some((p, _)) => p.to_string(),
        None => target.to_string(),
    };
    let mut heads: Vec<(String, String)> = headers.iter().filter(|(k, _)| PASSED_ON.iter().any(|p| p.eq_ignore_ascii_case(k))).cloned().collect();
    heads.push(("Authorization".into(), format!("Bearer {token}")));
    match request(&addr, port, Some(&fp), method, &target, &heads, body, wait, false) {
        Ok((answer, _)) => {
            book.seen(id, true);
            if answer.status == 401 {
                // the host revoked this computer (or forgot it): pairing again is the only way back
                book.unpaired(id);
            }
            defused(answer)
        }
        // it is there, only slow: said so, and not marked offline
        Err(Fail::Slow) => {
            book.seen(id, true);
            Answer::json(504, json!({"error": "took too long"}))
        }
        Err(why) => {
            book.seen(id, false);
            Answer::json(502, json!({"error": if why == Fail::Changed { "identity changed" } else { "offline" }}))
        }
    }
}

/// Ask every saved computer whether it is there (its hello, pinned to its certificate), and if any offline
/// machine is reachable via UDP LAN rediscovery (DHCP IP change), update its address and re-check.
pub fn check_all(book: &Book) {
    let me = remote_common::identity();
    let me_id = me["id"].as_str().unwrap_or("");
    check_all_with_rediscover(book, me_id, QUICK_WAIT, FIND_WAIT, &broadcast_targets(), false);
}

pub(crate) fn check_all_with_rediscover(book: &Book, me_id: &str, wait: Duration, find_wait: Duration, targets: &[SocketAddr], force_rediscover: bool) {
    check_all_within(book, wait);
    if !remote_common::SUPPORTED || targets.is_empty() {
        return;
    }
    let any_offline = book.all().into_iter().any(|m| m["online"] != true);
    if !any_offline {
        return;
    }
    let due = {
        let mut last = LAST_REDISCOVER.lock().unwrap_or_else(|e| e.into_inner());
        let ok = force_rediscover || last.is_none_or(|t| t.elapsed() >= REDISCOVER_COOLDOWN);
        if ok {
            *last = Some(Instant::now());
        }
        ok
    };
    if !due {
        return;
    }
    let before: Vec<(String, String, u64)> = book
        .all()
        .into_iter()
        .map(|m| (m["id"].as_str().unwrap_or("").to_string(), m["addr"].as_str().unwrap_or("").to_string(), m["port"].as_u64().unwrap_or(0)))
        .collect();
    let _ = discover_on(book, me_id, "0.0.0.0:0", targets, find_wait);
    let moved = book.all().into_iter().any(|m| {
        let id = m["id"].as_str().unwrap_or("");
        let addr = m["addr"].as_str().unwrap_or("");
        let port = m["port"].as_u64().unwrap_or(0);
        before.iter().any(|(bid, baddr, bport)| bid == id && (baddr != addr || *bport != port))
    });
    if moved {
        check_all_within(book, wait);
    }
}

/// Each computer is asked on its own thread, within `wait`, so one slow computer cannot hold up the others or the
/// next round.
pub(crate) fn check_all_within(book: &Book, wait: Duration) {
    thread::scope(|s| {
        for id in book.ids() {
            s.spawn(move || {
                let Some((addr, port, fp, _)) = book.route(&id) else { return };
                let hello = match call_json(&addr, port, Some(&fp), "GET", "/remote/hello", None, wait) {
                    Ok((200, v, _)) if v["id"] == id.as_str() => Some(v),
                    _ => None,
                };
                book.seen(&id, hello.is_some());
                if let Some(v) = hello {
                    book.renamed(&id, v["name"].as_str().unwrap_or(""));
                }
            });
        }
    });
}

// ---- finding ----

/// One answer to "who is there".
struct Reply {
    id: String,
    name: String,
    addr: String,
    port: u16,
    fp: String,
}

/// Send "who is there" from `bind` to each of `targets`, collect answers for `wait`, and list them, one row for each
/// computer and certificate. Anyone on the network can answer with any id and fingerprint, so a saved computer is
/// listed (as paired) only with its own certificate, and only at its saved address or at a new address that shows
/// that certificate when asked (its hello, pinned); only then is its saved address moved there. An answer with a
/// saved computer's id and another certificate is at most a row of its own, never paired.
pub fn discover_on(book: &Book, me_id: &str, bind: &str, targets: &[SocketAddr], wait: Duration) -> Value {
    let Ok(sock) = UdpSocket::bind(bind) else { return json!({"found": []}) };
    let _ = sock.set_broadcast(true);
    for t in targets {
        let _ = sock.send_to(DISCOVER_ASK, t);
    }
    let mut replies: Vec<Reply> = Vec::new();
    let end = Instant::now() + wait;
    let mut buf = vec![0u8; 64 * 1024];
    while let Some(left) = end.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) {
        let _ = sock.set_read_timeout(Some(left));
        let (n, from) = match sock.recv_from(&mut buf) {
            Ok(got) => got,
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => break,
            Err(_) => continue,
        };
        let Ok(v) = serde_json::from_slice::<Value>(&buf[..n]) else { continue };
        let (id, fp) = (v["id"].as_str().unwrap_or(""), v["fp"].as_str().unwrap_or("").to_ascii_lowercase());
        let port = v["port"].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(0);
        let addr = from.ip().to_string();
        if v["fridae"] != 1 || id.is_empty() || id == me_id || port == 0 || fp.is_empty() || replies.len() >= 256 {
            continue;
        }
        if replies.iter().any(|r| r.id == id && r.fp == fp && r.addr == addr && r.port == port) {
            continue;
        }
        let name = v["name"].as_str().filter(|n| !n.trim().is_empty()).unwrap_or("Other computer").chars().take(80).collect();
        replies.push(Reply { id: id.into(), name, addr, port, fp });
    }

    let saved: Vec<Value> = book.all();
    let mut found: Vec<Value> = Vec::new();
    let mut done: Vec<(String, String)> = Vec::new();
    for r in &replies {
        if done.iter().any(|(id, fp)| *id == r.id && *fp == r.fp) {
            continue;
        }
        done.push((r.id.clone(), r.fp.clone()));
        let row = |c: &Reply, paired: bool| json!({"id": c.id, "name": c.name, "addr": c.addr, "port": c.port, "fp": c.fp, "paired": paired});
        let Some(mine) = saved.iter().find(|m| m["id"] == r.id.as_str()) else {
            found.push(row(r, false));
            continue;
        };
        if mine["fp"] != r.fp.as_str() {
            found.push(row(r, false));
            continue;
        }
        // the saved computer's own certificate: where it was, or where it shows that certificate now
        let all: Vec<&Reply> = replies.iter().filter(|c| c.id == r.id && c.fp == r.fp).collect();
        let chosen = all.iter().find(|c| mine["addr"] == c.addr.as_str() && mine["port"] == c.port).copied().or_else(|| shows_certificate(&all));
        let Some(c) = chosen else { continue };
        if mine["addr"] != c.addr.as_str() || mine["port"] != c.port {
            let old_addr = mine["addr"].as_str().unwrap_or("").to_string();
            let old_port = mine["port"].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(0);
            book.change(|list| {
                if let Some(m) = list.iter_mut().find(|m| m.id == c.id && m.fp == c.fp) {
                    m.addr = c.addr.clone();
                    m.port = c.port;
                }
            });
            if !old_addr.is_empty() && old_port > 0 {
                pool_evict(&old_addr, old_port, &c.fp);
            }
        }
        found.push(row(c, mine["paired"] == true));
    }
    json!({"found": found})
}

/// The first of these answers (all with one id and certificate) whose address really has that certificate: each is
/// asked for its hello, pinned, at once, within `PROVE_WAIT`.
fn shows_certificate<'a>(all: &[&'a Reply]) -> Option<&'a Reply> {
    let proven: Vec<bool> = thread::scope(|s| {
        let asks: Vec<_> = all
            .iter()
            .map(|c| s.spawn(move || matches!(call_json(&c.addr, c.port, Some(&c.fp), "GET", "/remote/hello", None, PROVE_WAIT), Ok((200, v, _)) if v["id"] == c.id.as_str())))
            .collect();
        asks.into_iter().map(|a| a.join().unwrap_or(false)).collect()
    });
    all.iter().zip(proven).find(|(_, ok)| *ok).map(|(c, _)| *c)
}

/// Where "who is there" goes on the real network: everyone on every network this computer is on.
fn broadcast_targets() -> Vec<SocketAddr> {
    let mut out = vec![SocketAddr::from(([255, 255, 255, 255], DISCOVER_PORT))];
    for b in directed_broadcasts() {
        let a = SocketAddr::from((b, DISCOVER_PORT));
        if !out.contains(&a) {
            out.push(a);
        }
    }
    out
}

/// Each IPv4 network's own broadcast address (some routers drop 255.255.255.255 between Wi-Fi and cable).
#[cfg(windows)]
fn directed_broadcasts() -> Vec<[u8; 4]> {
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
    let mut buf: Vec<u64> = Vec::new(); // u64 for the alignment the adapter records need
    // SAFETY: the buffer is as large as `size` says; the system fills a linked list inside it, which is only read
    // while the buffer lives.
    unsafe {
        let mut tries = 0;
        loop {
            buf.resize((size as usize).div_ceil(8), 0);
            let first = buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
            let r = GetAdaptersAddresses(AF_INET as u32, flags, std::ptr::null(), first, &mut size);
            if r == 0 {
                break;
            }
            tries += 1;
            if r != ERROR_BUFFER_OVERFLOW || tries > 3 {
                return vec![];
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
                    // a SOCKADDR_IN: family (2 bytes), port (2), then the address (4)
                    if !sa.is_null() && ua.Address.iSockaddrLength >= 8 && *sa.cast::<u16>() == AF_INET {
                        let ip = u32::from_be_bytes([*sa.add(4), *sa.add(5), *sa.add(6), *sa.add(7)]);
                        let len = u32::from(ua.OnLinkPrefixLength);
                        if (1..31).contains(&len) {
                            out.push((ip | (u32::MAX >> len)).to_be_bytes());
                        }
                    }
                    u = ua.Next;
                }
            }
            a = ad.Next;
        }
        out
    }
}

/// (A Mac's and Linux's list of networks: `getifaddrs`.)
#[cfg(unix)]
fn directed_broadcasts() -> Vec<[u8; 4]> {
    networks().into_iter().filter_map(|(ip, mask)| (1..31).contains(&mask.leading_ones()).then(|| (ip | !mask).to_be_bytes())).collect()
}

/// This computer's own IPv4 addresses on its networks (loopback left out): what another computer types to reach it.
#[cfg(unix)]
pub fn local_addresses() -> Vec<std::net::Ipv4Addr> {
    let mut out: Vec<std::net::Ipv4Addr> = networks().into_iter().map(|(ip, _)| ip.into()).collect();
    out.dedup();
    out
}

/// Each network that is up, not loopback, and IPv4: its address and mask.
#[cfg(unix)]
pub(crate) fn networks() -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut first: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs fills a linked list that is only read until freeifaddrs; each address is read as the
    // sockaddr_in its family says it is.
    unsafe {
        if libc::getifaddrs(&mut first) != 0 {
            return out;
        }
        let mut a = first;
        while !a.is_null() {
            let ad = &*a;
            let flags = ad.ifa_flags as libc::c_int;
            // (a container's bridge is no network another computer is on: Docker's, Podman's, libvirt's)
            let name = if ad.ifa_name.is_null() { String::new() } else { std::ffi::CStr::from_ptr(ad.ifa_name).to_string_lossy().into_owned() };
            let up = flags & libc::IFF_UP != 0 && flags & libc::IFF_LOOPBACK == 0 && !container_bridge(&name);
            if up && !ad.ifa_addr.is_null() && !ad.ifa_netmask.is_null() && i32::from((*ad.ifa_addr).sa_family) == libc::AF_INET {
                let ip = u32::from_be((*ad.ifa_addr.cast::<libc::sockaddr_in>()).sin_addr.s_addr);
                let mask = u32::from_be((*ad.ifa_netmask.cast::<libc::sockaddr_in>()).sin_addr.s_addr);
                out.push((ip, mask));
            }
            a = ad.ifa_next;
        }
        libc::freeifaddrs(first);
    }
    out
}

/// Whether a network interface's name is a container's or a virtual machine's bridge (Linux names them so).
fn container_bridge(name: &str) -> bool {
    ["docker", "br-", "veth", "virbr", "cni", "podman", "lxcbr", "lxdbr", "flannel"].iter().any(|p| name.starts_with(p))
}

#[cfg(not(any(windows, unix)))]
fn directed_broadcasts() -> Vec<[u8; 4]> {
    vec![]
}

// ---- the page's API and the server's forwarding ----

/// GET /api/remote/machines
pub fn api_machines() -> Value {
    let me = remote_common::identity();
    json!({"this": {"id": me["id"], "name": me["name"]}, "machines": book().all()})
}

/// POST /api/remote/discover | pair | forget
pub fn api_post(path: &str, body: &Value) -> Value {
    match path {
        "/api/remote/discover" => {
            if !remote_common::SUPPORTED {
                return json!({"found": [], "error": remote_common::NOT_HERE});
            }
            let me = remote_common::identity();
            discover_on(book(), me["id"].as_str().unwrap_or(""), "0.0.0.0:0", &broadcast_targets(), FIND_WAIT)
        }
        "/api/remote/pair" => {
            let me = remote_common::identity();
            let answer = pair_with(book(), &me, body);
            // pairing once is enough: the other computer can reach this one too
            if answer["ok"] == true {
                crate::remote_host::on_for_pairing();
                if let Some(id) = answer["machine"]["id"].as_str() {
                    offer_back(book(), id, me["name"].as_str().unwrap_or(""), crate::remote_host::offer_for, crate::remote_host::withdraw);
                }
            }
            answer
        }
        "/api/remote/ask" | "/api/remote/ask-wait" => {
            let me = remote_common::identity();
            // one way only: with no code, nothing shows that the computer which answered is the one the user meant
            // (any computer on the network can say yes), so it is never given a way back in here, and this
            // computer's network access is left as it was. Paired with a code, both can reach each other.
            if path == "/api/remote/ask" { ask_to_pair(book(), &me, body) } else { ask_wait(book(), body) }
        }
        "/api/remote/forget" => {
            book().forget(body["id"].as_str().unwrap_or(""));
            json!({"ok": true})
        }
        _ => json!({"error": "not found"}),
    }
}

/// Any method on `/m/<machine id>/<rest>`: pass it on and stream the answer back. The caller has checked the page
/// token; `url` is the request's address with its query.
pub fn serve(req: tiny_http::Request, url: &str) {
    serve_with(book(), req, url)
}

/// `serve` with the saved computers given (the end-to-end test passes its own).
pub(crate) fn serve_with(book: &Book, mut req: tiny_http::Request, url: &str) {
    use tiny_http::{Header, Response, StatusCode};
    let answer = match split_m(url) {
        None => Answer::json(404, json!({"error": "unknown computer"})),
        Some((id, target)) => {
            let headers: Vec<(String, String)> = req.headers().iter().map(|h| (h.field.as_str().to_string(), h.value.as_str().to_string())).collect();
            let mut body = Vec::new();
            let _ = req.as_reader().take(BODY_LIMIT).read_to_end(&mut body);
            let method = req.method().as_str().to_string();
            forward(book, &id, &method, &target, &headers, &body)
        }
    };
    let headers = answer
        .headers
        .iter()
        // what `defused` kept, and the two it added (an answer made here has only its type)
        .filter(|(k, _)| PASSED_BACK.iter().chain(&["Content-Security-Policy", "X-Content-Type-Options"]).any(|n| n.eq_ignore_ascii_case(k)))
        .filter_map(|(k, v)| Header::from_bytes(k.as_bytes(), v.as_bytes()).ok())
        .collect();
    let len = answer.len.and_then(|n| usize::try_from(n).ok());
    let _ = req.respond(Response::new(StatusCode(answer.status), headers, answer.body, len, None));
}

const REMOTE_BUS_CAP: usize = 4_096;

struct RemoteBusState {
    items: VecDeque<(usize, Value)>,
    next_id: usize,
}

impl RemoteBusState {
    const fn new() -> Self {
        Self { items: VecDeque::new(), next_id: 1 }
    }

    fn push(&mut self, ev: Value) {
        let id = self.next_id;
        self.next_id += 1;
        self.items.push_back((id, ev));
        while self.items.len() > REMOTE_BUS_CAP {
            self.items.pop_front();
        }
    }
}

struct RemoteBus {
    state: Mutex<RemoteBusState>,
    cond: Condvar,
}

static REMOTE_BUS: LazyLock<RemoteBus> = LazyLock::new(|| RemoteBus { state: Mutex::new(RemoteBusState::new()), cond: Condvar::new() });
static REMOTE_SUBS: AtomicUsize = AtomicUsize::new(0);
static NEXT_REMOTE_SUB: AtomicU64 = AtomicU64::new(1);
static REMOTE_FOLLOWERS: LazyLock<Mutex<HashMap<String, Arc<AtomicBool>>>> = LazyLock::new(Default::default);

impl RemoteBus {
    fn current_id(&self) -> usize {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).next_id.saturating_sub(1)
    }

    fn push(&self, ev: Value) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.push(ev);
        self.cond.notify_all();
    }

    fn wake_all(&self) {
        let _s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        self.cond.notify_all();
    }

    fn wait_after(&self, after: usize, wait: Duration) -> (usize, Vec<Value>) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !crate::agents::shutting() && s.next_id.saturating_sub(1) <= after {
            s = self.cond.wait_timeout(s, wait).unwrap_or_else(|e| e.into_inner()).0;
        }
        let mut out = Vec::new();
        let mut max_id = after;
        for (id, ev) in &s.items {
            if *id > after {
                max_id = max_id.max(*id);
                out.push(ev.clone());
            }
        }
        (max_id, out)
    }
}

fn fetch_remote_json(machine_id: &str, path: &str, wait: Duration) -> Option<Value> {
    let ans = forward_within(book(), machine_id, "GET", path, &[], &[], wait);
    if ans.status != 200 {
        return None;
    }
    serde_json::from_reader::<_, Value>(ans.body).ok().filter(|v| v["events"].is_array())
}

fn follow_remote_machine(machine_id: String, stop: Arc<AtomicBool>) {
    let mut cursor: Option<u64> = None;
    let mut boot = String::new();
    let mut down = true;
    let mut behind = false;
    let mut wait_ms: u64 = 2_000;
    let mut zero_subs_since: Option<Instant> = None;

    while !stop.load(Ordering::Acquire) && !crate::agents::shutting() {
        if REMOTE_SUBS.load(Ordering::Acquire) == 0 {
            let idle = zero_subs_since.get_or_insert_with(Instant::now);
            if idle.elapsed() >= Duration::from_secs(30) {
                break;
            }
        } else {
            zero_subs_since = None;
        }

        if !book().list.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|m| m.id == machine_id) {
            break;
        }

        if behind {
            if let Some(r) = fetch_remote_json(&machine_id, "/api/events?after=0&wait=0", EVENTS_WAIT) {
                let evs = r["events"].as_array().cloned().unwrap_or_default();
                let newest = evs.iter().filter_map(|e| e["id"].as_u64()).max().unwrap_or(0);
                let new_boot = r["boot"].as_str().unwrap_or("").to_string();
                let cur = cursor.unwrap_or(0);
                if new_boot != boot || newest < cur {
                    cursor = Some(newest);
                }
                boot = new_boot;
                behind = false;
                down = false;
                wait_ms = 2_000;
                REMOTE_BUS.push(json!({"machine": machine_id, "online": true, "resync": true, "boot": boot}));
            } else {
                down = true;
                REMOTE_BUS.push(json!({"machine": machine_id, "online": false}));
                thread::sleep(Duration::from_millis(wait_ms));
                wait_ms = (wait_ms * 2).min(30_000);
            }
            continue;
        }

        let after_q = cursor.unwrap_or(0);
        let q = if cursor.is_none() {
            format!("/api/events?after={after_q}&wait=0")
        } else {
            format!("/api/events?after={after_q}")
        };
        let Some(r) = fetch_remote_json(&machine_id, &q, EVENTS_WAIT) else {
            down = true;
            if cursor.is_some() {
                behind = true;
            }
            REMOTE_BUS.push(json!({"machine": machine_id, "online": false}));
            thread::sleep(Duration::from_millis(wait_ms));
            wait_ms = (wait_ms * 2).min(30_000);
            continue;
        };

        let first = cursor.is_none();
        let new_boot = r["boot"].as_str().unwrap_or("").to_string();
        if !first && new_boot != boot {
            behind = true;
            continue;
        }
        boot = new_boot;
        let evs = r["events"].as_array().cloned().unwrap_or_default();
        let mut after = cursor.unwrap_or(0);
        for e in &evs {
            if let Some(id) = e["id"].as_u64() {
                after = after.max(id);
            }
        }
        cursor = Some(after);
        wait_ms = 2_000;
        let was_down = down;
        down = false;
        if !evs.is_empty() || first || was_down {
            REMOTE_BUS.push(json!({
                "machine": machine_id,
                "online": true,
                "first": first,
                "resync": was_down && !first,
                "boot": boot,
                "events": evs,
            }));
        }
    }

    let mut map = REMOTE_FOLLOWERS.lock().unwrap_or_else(|e| e.into_inner());
    if map.get(&machine_id).is_some_and(|s| Arc::ptr_eq(s, &stop)) {
        map.remove(&machine_id);
    }
}

fn parse_remote_cursors(raw: Option<&str>) -> HashMap<String, (String, u64)> {
    let mut out = HashMap::new();
    let Some(raw) = raw.filter(|s| !s.is_empty()) else {
        return out;
    };
    for part in raw.split(',').take(64) {
        let mut it = part.splitn(3, ':');
        let (Some(id), Some(boot), Some(cur)) = (it.next(), it.next(), it.next()) else {
            continue;
        };
        if id.is_empty() || boot.is_empty() {
            continue;
        }
        if let Ok(n) = cur.parse::<u64>()
            && n > 0
        {
            out.insert(id.to_string(), (boot.to_string(), n));
        }
    }
    out
}

fn ensure_remote_followers(sub_id: u64, hydrate_existing: bool, client_cursors: &HashMap<String, (String, u64)>) -> HashSet<String> {
    let ids: Vec<String> = book().list.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|m| m.id.clone()).collect();
    let active_set: HashSet<String> = ids.iter().cloned().collect();
    let mut already_running: Vec<String> = Vec::new();
    {
        let mut map = REMOTE_FOLLOWERS.lock().unwrap_or_else(|e| e.into_inner());
        map.retain(|k, stop| {
            if !active_set.contains(k) {
                stop.store(true, Ordering::Release);
                false
            } else {
                true
            }
        });
        for id in ids {
            if map.contains_key(&id) {
                if hydrate_existing {
                    already_running.push(id);
                }
            } else {
                let stop = Arc::new(AtomicBool::new(false));
                map.insert(id.clone(), stop.clone());
                thread::spawn(move || follow_remote_machine(id, stop));
            }
        }
    }
    if !hydrate_existing {
        return HashSet::new();
    }
    let pending: HashSet<String> = already_running.iter().cloned().collect();
    // Warm reload hydration for followers that were already active before this browser subscriber connected.
    for id in already_running {
        let cursor_hint = client_cursors.get(&id).cloned();
        thread::spawn(move || {
            if let Some((expected_boot, after)) = cursor_hint {
                if let Some(r) = fetch_remote_json(&id, &format!("/api/events?after={after}&wait=0"), QUICK_WAIT) {
                    let new_boot = r["boot"].as_str().unwrap_or("").to_string();
                    let evs = r["events"].as_array().cloned().unwrap_or_default();
                    if !expected_boot.is_empty() && new_boot == expected_boot {
                        REMOTE_BUS.push(json!({
                            "to_sub": sub_id,
                            "machine": id,
                            "online": true,
                            "first": false,
                            "boot": new_boot,
                            "events": evs,
                        }));
                    } else {
                        let mut newest = evs.iter().filter_map(|e| e["id"].as_u64()).max().unwrap_or(0);
                        if newest == 0
                            && let Some(fresh) = fetch_remote_json(&id, "/api/events?after=0&wait=0", QUICK_WAIT)
                        {
                            newest = fresh["events"].as_array().into_iter().flatten().filter_map(|e| e["id"].as_u64()).max().unwrap_or(0);
                        }
                        REMOTE_BUS.push(json!({
                            "to_sub": sub_id,
                            "machine": id,
                            "online": true,
                            "resync": true,
                            "boot": new_boot,
                            "cursor": newest,
                        }));
                    }
                } else {
                    REMOTE_BUS.push(json!({
                        "to_sub": sub_id,
                        "machine": id,
                        "online": false,
                    }));
                }
            } else if let Some(r) = fetch_remote_json(&id, "/api/events?after=0&wait=0", QUICK_WAIT) {
                let boot = r["boot"].as_str().unwrap_or("").to_string();
                let evs = r["events"].as_array().cloned().unwrap_or_default();
                REMOTE_BUS.push(json!({
                    "to_sub": sub_id,
                    "machine": id,
                    "online": true,
                    "first": true,
                    "boot": boot,
                    "events": evs,
                }));
            } else {
                REMOTE_BUS.push(json!({
                    "to_sub": sub_id,
                    "machine": id,
                    "online": false,
                }));
            }
        });
    }
    pending
}

/// Multiplexed SSE stream (`GET /api/remote/events/stream`) replacing per-machine browser long-polls.
/// Wake any live `/api/remote/events/stream` listeners immediately on shutdown.
pub fn wake_events() {
    REMOTE_BUS.wake_all();
}

pub fn serve_events_stream(req: tiny_http::Request, cursors_raw: Option<&str>, web_mode: bool) {
    let sub_id = NEXT_REMOTE_SUB.fetch_add(1, Ordering::Relaxed);
    struct SubGuard;
    impl Drop for SubGuard {
        fn drop(&mut self) {
            REMOTE_SUBS.fetch_sub(1, Ordering::AcqRel);
        }
    }
    REMOTE_SUBS.fetch_add(1, Ordering::AcqRel);
    let _sub_guard = SubGuard;

    let mut w = req.into_writer();
    if crate::server::write_sse_head(&mut *w, web_mode).is_err() {
        return;
    }
    if crate::server::write_sse_chunk(&mut *w, b": ok\n\n").is_err() {
        return;
    }

    let mut cursor = REMOTE_BUS.current_id();
    let client_cursors = parse_remote_cursors(cursors_raw);
    let mut pending_hydrate = ensure_remote_followers(sub_id, true, &client_cursors);
    let hydrate_started = Instant::now();
    let mut buffered: HashMap<String, Vec<Value>> = HashMap::new();

    let mut last_sync = Instant::now();
    while !crate::agents::shutting() {
        if last_sync.elapsed() >= CHECK_EVERY {
            last_sync = Instant::now();
            let _ = ensure_remote_followers(sub_id, false, &HashMap::new());
        }
        let wait = if pending_hydrate.is_empty() { Duration::from_secs(15) } else { Duration::from_secs(2) };
        let (next_cursor, batch) = REMOTE_BUS.wait_after(cursor, wait);
        cursor = next_cursor;
        if crate::agents::shutting() {
            break;
        }
        let mut wrote = false;
        if !pending_hydrate.is_empty() && hydrate_started.elapsed() >= QUICK_WAIT + Duration::from_secs(2) {
            for m in pending_hydrate.drain() {
                if let Some(items) = buffered.remove(&m) {
                    for b in items {
                        let frame = format!("data: {}\n\n", b);
                        if crate::server::write_sse_chunk(&mut *w, frame.as_bytes()).is_err() {
                            return;
                        }
                        wrote = true;
                    }
                }
            }
        }
        for mut item in batch {
            let targeted_to_me = match item.get("to_sub").and_then(Value::as_u64) {
                Some(target) if target != sub_id => continue,
                Some(_) => {
                    if let Some(obj) = item.as_object_mut() {
                        obj.remove("to_sub");
                    }
                    true
                }
                None => false,
            };
            let m = item["machine"].as_str().unwrap_or("").to_string();
            if targeted_to_me {
                pending_hydrate.remove(&m);
                let frame = format!("data: {}\n\n", item);
                if crate::server::write_sse_chunk(&mut *w, frame.as_bytes()).is_err() {
                    return;
                }
                wrote = true;
                if let Some(items) = buffered.remove(&m) {
                    for b in items {
                        let frame = format!("data: {}\n\n", b);
                        if crate::server::write_sse_chunk(&mut *w, frame.as_bytes()).is_err() {
                            return;
                        }
                        wrote = true;
                    }
                }
            } else if !m.is_empty() && pending_hydrate.contains(&m) {
                let buf = buffered.entry(m).or_default();
                if buf.len() < 256 {
                    buf.push(item);
                }
            } else {
                let frame = format!("data: {}\n\n", item);
                if crate::server::write_sse_chunk(&mut *w, frame.as_bytes()).is_err() {
                    return;
                }
                wrote = true;
            }
        }
        if !wrote && crate::server::write_sse_chunk(&mut *w, b": ping\n\n").is_err() {
            return;
        }
    }
    crate::server::write_sse_end(&mut *w);
}

#[cfg(test)]
#[path = "remote_client_tests.rs"]
mod tests;
