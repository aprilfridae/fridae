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
    fs, io,
    path::{Path, PathBuf},
};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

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

/// The folder for remote control's own files (identity, paired devices, saved computers): outside the work
/// folder, the projects and the kit, so no AI is handed it. On a Mac or Linux only this user may open it.
pub fn dir() -> PathBuf {
    let d = folder();
    let _ = fs::create_dir_all(&d);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&d, fs::Permissions::from_mode(0o700));
    }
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
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.{}.tmp", random_hex(8)));
    let mut open = fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    let written = open.open(&tmp).and_then(|mut f| {
        io::Write::write_all(&mut f, bytes)?;
        f.sync_all()
    });
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(tmp)
}

/// Fill `buf` from the system's secure random source.
pub fn random(buf: &mut [u8]) {
    getrandom::fill(buf).expect("the system's secure random source failed");
}

pub fn random_hex(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    random(&mut b);
    hex(&b)
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// A new pairing code: `CODE_LEN` letters from `CODE_ALPHABET` (shown as two groups of five with a dash).
pub fn new_code() -> String {
    let mut out = String::new();
    while out.len() < CODE_LEN {
        let mut b = [0u8; 16];
        random(&mut b);
        // only bytes below the largest multiple of the alphabet's size, so every letter is as likely
        let lim = 256 - 256 % CODE_ALPHABET.len();
        for x in b {
            if (x as usize) < lim && out.len() < CODE_LEN {
                out.push(CODE_ALPHABET[x as usize % CODE_ALPHABET.len()] as char);
            }
        }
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
    if key.len() > 64 {
        k[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(k.map(|b| b ^ 0x36));
    inner.update(msg);
    let mut outer = Sha256::new();
    outer.update(k.map(|b| b ^ 0x5c));
    outer.update(inner.finalize());
    outer.finalize().into()
}

/// PBKDF2-HMAC-SHA256 with a 32-byte result (one block).
pub fn pbkdf2_sha256(password: &[u8], salt: &[u8], rounds: u32) -> [u8; 32] {
    let mut s = salt.to_vec();
    s.extend_from_slice(&1u32.to_be_bytes());
    let mut u = hmac_sha256(password, &s);
    let mut out = u;
    for _ in 1..rounds {
        u = hmac_sha256(password, &u);
        for (o, x) in out.iter_mut().zip(u) {
            *o ^= x;
        }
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
pub fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The SHA-256 of a device token, as the host keeps it (lowercase hex): the token itself is never stored there.
pub fn token_hash(token: &str) -> String {
    hex(&Sha256::digest(token.as_bytes()))
}

/// This computer: `{id, name, system_name}`. The id is made once and kept (`identity.json`); the name is the one
/// the user gave it in Settings › Other computers (kept there too), or else the computer's own (`system_name`).
pub fn identity() -> Value {
    identity_at(&dir())
}

fn identity_at(d: &Path) -> Value {
    let path = d.join("identity.json");
    let saved = fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()).unwrap_or_default();
    let id = saved["id"].as_str().filter(|s| s.len() == 32).map(str::to_string).unwrap_or_else(|| {
        let id = random_hex(16);
        let mine = json!({"id": id}).to_string();
        // made once: when another thread made it first, its id is the one
        match write_private_new(&path, mine.as_bytes()) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                let theirs = fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok());
                match theirs.as_ref().and_then(|v| v["id"].as_str()).filter(|s| s.len() == 32) {
                    Some(t) => t.to_string(),
                    // what is there is not a whole identity (left by an older copy): replaced
                    None => {
                        let _ = write_private(&path, mine.as_bytes());
                        id
                    }
                }
            }
            _ => id,
        }
    });
    let given = saved["name"].as_str().map(clean_name).filter(|n| !n.is_empty());
    json!({"id": id, "name": given.unwrap_or_else(computer_name), "system_name": computer_name()})
}

/// A name as typed: control characters dropped, trimmed, at most 60 characters.
fn clean_name(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect::<String>().trim().chars().take(60).collect::<String>().trim().to_string()
}

/// Give this computer a name of the user's own (shown here and on their other computers); blank brings back the
/// system's.
pub fn set_name(name: &str) {
    set_name_at(&dir(), name)
}

fn set_name_at(d: &Path, name: &str) {
    let id = identity_at(d)["id"].clone();
    let name = clean_name(name);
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
