//! Shared persistence, JSON validation, and string-enum helpers used across backend stores.

use std::{
    cell::RefCell,
    hash::{BuildHasherDefault, Hasher},
    io::{BufRead, BufReader},
};

use serde::{Serialize, de::DeserializeOwned};

use crate::prelude::*;

#[derive(Default, Clone, Copy)]
pub(crate) struct Fx(u64);

impl Fx {
    const K: u64 = 0x517c_c1b7_2722_0a95;
    #[inline]
    fn mix(&mut self, v: u64) { self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(Self::K); }
}

impl Hasher for Fx {
    fn write(&mut self, bytes: &[u8]) {
        let mut chunks = bytes.chunks_exact(8);
        for c in &mut chunks { self.mix(u64::from_le_bytes(c.try_into().unwrap())); }
        for &b in chunks.remainder() { self.mix(b as u64); }
    }
    #[inline]
    fn write_u8(&mut self, b: u8) { self.mix(b as u64); }
    #[inline]
    fn write_u32(&mut self, v: u32) { self.mix(v as u64); }
    #[inline]
    fn write_u64(&mut self, v: u64) { self.mix(v); }
    fn finish(&self) -> u64 {
        let mut h = self.0;
        h = (h ^ (h >> 33)).wrapping_mul(0xff51_afd7_ed55_8ccd);
        h = (h ^ (h >> 33)).wrapping_mul(0xc4ce_b9fe_1a85_ec53);
        h ^ (h >> 33)
    }
}

pub(crate) type FxMap<K, V> = HashMap<K, V, BuildHasherDefault<Fx>>;

/// Generates `as_str`, `parse`, `Display`, `to_json`, and `from_json` for string-backed enums.
#[macro_export]
macro_rules! str_enum {
    (
        $(#[$meta:meta])*
        $vis:vis enum $Name:ident {
            $($(#[$vmeta:meta])* $Variant:ident => $str:literal $(| $alias:literal)*),* $(,)?
        }
    ) => {
        $(#[$meta])*
        $vis enum $Name {
            $($(#[$vmeta])* $Variant,)*
        }

        impl $Name {
            /// Returns the canonical wire string for this variant.
            pub const fn as_str(&self) -> &'static str {
                match self {
                    $(Self::$Variant => $str,)*
                }
            }

            /// Parses a trimmed, case-insensitive string into this enum variant.
            pub fn parse(raw: &str) -> Option<Self> {
                match raw.trim().to_ascii_lowercase().as_str() {
                    $($str $(| $alias)* => Some(Self::$Variant),)*
                    _ => None,
                }
            }
        }

        impl std::fmt::Display for $Name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

thread_local! {
    static JSON_WRITE_BUF: RefCell<Vec<u8>> = RefCell::new(Vec::with_capacity(8192));
}

fn write_json_inner<T: Serialize>(path: &Path, val: &T, private: bool, pretty: bool, durable: bool) -> Result {
    JSON_WRITE_BUF.with(|cell| {
        let mut buf = cell.borrow_mut();
        buf.clear();
        if pretty { serde_json::to_writer_pretty(&mut *buf, val) } else { serde_json::to_writer(&mut *buf, val) }
            .map_err(|e| format!("write {} failed: {e}", path.display()))?;
        let write = |file: &mut fs::File| file.write_all(&buf);
        let io_res = if durable {
            paths::write_atomic_with(path, private, false, write)
        } else {
            paths::write_atomic_fast_with(path, private, write)
        };
        let res = io_res.map_err(|e| format!("write {} failed: {e}", path.display()));
        if buf.capacity() > 512 * 1024 {
            *buf = Vec::new();
        }
        res
    })
}

/// Atomically serializes `val` as compact JSON to `path` with full sync durability.
pub fn atomic_write_json<T: Serialize>(path: &Path, val: &T, private: bool) -> Result {
    write_json_inner(path, val, private, false, true)
}

/// Atomically serializes `val` as pretty-printed JSON to `path` with full sync durability.
pub fn atomic_write_json_pretty<T: Serialize>(path: &Path, val: &T, private: bool) -> Result {
    write_json_inner(path, val, private, true, true)
}

/// Atomically serializes rebuildable cache/metadata JSON to `path` without `sync_all`.
pub(crate) fn atomic_write_json_fast<T: Serialize>(path: &Path, val: &T, private: bool) -> Result {
    write_json_inner(path, val, private, false, false)
}

/// Reads and deserializes JSON from `path`, returning `T::default()` if missing or invalid.
pub fn read_json_or_default<T: DeserializeOwned + Default>(path: &Path) -> T {
    let Ok(file) = fs::File::open(path) else {
        return T::default();
    };
    serde_json::from_reader(BufReader::new(file)).unwrap_or_default()
}

/// Preserves corrupt raw `bytes` at `<path>.bad` (`0o600` on Unix when `private` is true) and removes `path`.
pub fn backup_corrupt_bytes(path: &Path, bytes: &[u8], private: bool) -> PathBuf {
    let mut bad: OsString = path.as_os_str().to_os_string();
    bad.push(".bad");
    let bad_path = PathBuf::from(bad);
    if paths::write_atomic_file(&bad_path, bytes, private).is_ok() {
        let _ = fs::remove_file(path);
    } else {
        let _ = fs::rename(path, &bad_path);
    }
    bad_path
}

/// Best-effort backup of a corrupt store file at `path` to `<path>.bad` with `0o600` permissions.
pub fn backup_corrupt_file(path: &Path) -> PathBuf {
    match fs::read(path) {
        Ok(bytes) => backup_corrupt_bytes(path, &bytes, true),
        Err(_) => {
            let mut bad: OsString = path.as_os_str().to_os_string();
            bad.push(".bad");
            let bad_path = PathBuf::from(bad);
            let _ = fs::rename(path, &bad_path);
            bad_path
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FileSig {
    pub(crate) exists: bool,
    pub(crate) len: u64,
    pub(crate) mtime: Option<SystemTime>,
    pub(crate) mtime_ns: u64,
    pub(crate) ino: u64,
    #[cfg(unix)]
    pub(crate) ctime: i64,
    #[cfg(unix)]
    pub(crate) ctime_nsec: i64,
    #[cfg(windows)]
    pub(crate) creation_time: u64,
    #[cfg(windows)]
    pub(crate) last_write_time: u64,
}

impl FileSig {
    pub(crate) fn of(path: &Path) -> Self {
        let Ok(m) = fs::metadata(path) else {
            return Self {
                exists: false, len: 0, mtime: None, mtime_ns: 0, ino: 0,
                #[cfg(unix)] ctime: 0, #[cfg(unix)] ctime_nsec: 0,
                #[cfg(windows)] creation_time: 0, #[cfg(windows)] last_write_time: 0,
            };
        };
        #[cfg(unix)]
        let (ino, ctime, ctime_nsec) = {
            use std::os::unix::fs::MetadataExt;
            (m.ino(), m.ctime(), m.ctime_nsec())
        };
        #[cfg(not(unix))]
        let ino = 0;
        #[cfg(windows)]
        let (creation_time, last_write_time) = {
            use std::os::windows::fs::MetadataExt;
            (m.creation_time(), m.last_write_time())
        };
        let mtime = m.modified().ok();
        let mtime_ns = paths::changed(&m).as_nanos() as u64;
        Self {
            exists: true, len: m.len(), mtime, mtime_ns, ino,
            #[cfg(unix)] ctime, #[cfg(unix)] ctime_nsec,
            #[cfg(windows)] creation_time, #[cfg(windows)] last_write_time,
        }
    }

    /// True if mtime lacks sub-second precision and is recent enough that a same-second write could collide.
    pub(crate) fn coarse_and_recent(self) -> bool {
        let Some(mtime) = self.mtime else { return self.exists; };
        let subsec = paths::unix(mtime).subsec_nanos();
        #[cfg(unix)]
        let coarse = subsec == 0 && self.ctime_nsec == 0;
        #[cfg(not(unix))]
        let coarse = subsec == 0;
        coarse && mtime.elapsed().is_ok_and(|age| age < secs(2))
    }
}

/// A count that goes up when something changes, and a way to wait until it does.
pub(crate) struct Tick(Mutex<u64>, Condvar);

impl Tick {
    pub(crate) const fn new() -> Self { Self(Mutex::new(0), Condvar::new()) }
    pub(crate) fn now(&self) -> u64 { *lock(&self.0) }
    pub(crate) fn wake(&self) {
        let mut count = lock(&self.0);
        *count = count.wrapping_add(1);
        self.1.notify_all();
    }
    /// Returns at once when the count has moved on from `seen`.
    pub(crate) fn wait(&self, seen: u64, at_most: Duration) {
        let count = lock(&self.0);
        if *count == seen { drop(self.1.wait_for(count, at_most)); }
    }
}

/// Truncates `s` to at most `max` Unicode scalar values without splitting UTF-8 codepoints.
pub fn clamp_chars(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((idx, _)) => s[..idx].to_string(),
        None => s.to_string(),
    }
}

/// The letters and digits of `s`, with one dash for whatever is between them.
pub fn dashed(s: &str) -> String { s.split(|c: char| !c.is_ascii_alphanumeric()).nonempty().joined("-") }

/// Strips control characters, trims whitespace, and truncates to `max_chars` Unicode scalar values.
pub fn sanitize_single_line(raw: &str, max_chars: usize) -> String {
    let cleaned: String = raw.chars().filter(|c| !c.is_control()).collect();
    let trimmed = cleaned.trim();
    clamp_chars(trimmed, max_chars).trim().to_string()
}

/// Trimmed text, or nothing when that leaves nothing.
pub fn trimmed(v: Option<String>) -> Option<String> { v.as_deref().trimmed().owned() }

/// On one line, with single spaces.
pub(crate) fn flat_ws(s: &str) -> String { s.split_whitespace().joined(" ") }

/// Whole seconds since 1970.
pub fn now_unix() -> i64 { paths::now_secs().floor() as i64 }
pub fn now_iso() -> String { crate::civil::iso(now_unix()) }

/// A pipe read to its end; the first `cap` bytes are kept.
pub(crate) fn read_capped(mut r: impl Read, cap: u64) -> Vec<u8> {
    let mut out = Vec::new();
    let _ = (&mut r).take(cap).read_to_end(&mut out);
    let _ = io::copy(&mut r, &mut io::sink());
    out
}

/// A regular expression made while the app runs, compiled once while it stays in use.
pub(crate) fn compiled(pattern: &str) -> Option<regex::Regex> {
    static KEPT: Mutex<BTreeMap<String, Option<regex::Regex>>> = Mutex::new(BTreeMap::new());
    let mut kept = lock(&KEPT);
    if kept.len() >= 48 && !kept.contains_key(pattern) { kept.clear(); }
    kept.entry(pattern.into()).or_insert_with(|| regex::Regex::new(pattern).ok()).clone()
}

/// Reads a child's output to its end in a thread of its own, keeping the last `most` bytes of it.
pub(crate) fn keep_tail(mut pipe: impl Read + Send + 'static, tail: Arc<Mutex<String>>, most: usize) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut part = [0u8; 4096];
        while let Ok(n @ 1..) = pipe.read(&mut part) {
            let mut kept = lock(&tail);
            kept.push_str(&String::from_utf8_lossy(&part[..n]));
            if kept.len() > most {
                let cut = kept.ceil_char_boundary(kept.len() - most);
                kept.drain(..cut);
            }
        }
    })
}

/// Reads a child's output to its end in a thread of its own, and passes on the first thing `find` sees in a line of it.
pub(crate) fn first_in<T: Send + 'static>(pipe: impl Read + Send + 'static, find: fn(&str) -> Option<T>) -> mpsc::Receiver<T> {
    let (tx, rx) = mpsc::sync_channel(1);
    thread::spawn(move || {
        for found in BufReader::new(pipe).lines().map_while(Result::ok).filter_map(|l| find(&l)) { let _ = tx.try_send(found); }
    });
    rx
}

/// A child's output, read by a thread of its own so a full pipe never holds the child up.
pub(crate) fn read_all<R: Read + Send + 'static>(pipe: Option<R>) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut s = String::new();
        if let Some(mut r) = pipe { let _ = r.read_to_string(&mut s); }
        s
    })
}

/// Returns a trimmed, non-empty string if `v` is a JSON string.
pub fn opt_str(v: &Value) -> Option<String> {
    v.as_str().trimmed().owned()
}

/// Extracts and trims non-empty string field `k` from JSON object `v`.
pub fn trim_opt(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(opt_str)
}

/// Extracts required non-empty trimmed string field `k` from JSON object `v`.
#[cfg(test)]
pub fn req_str(v: &Value, k: &str) -> Result<String, String> {
    trim_opt(v, k).ok_or_else(|| format!("missing required field `{k}`"))
}

/// Parses a deduplicated string list from either a JSON string array or a comma-separated string.
pub fn parse_string_list(v: &Value, max_items: usize, max_item_chars: usize) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut push_clean = |raw: &str| -> bool {
        if out.len() >= max_items {
            return false;
        }
        let clean = sanitize_single_line(raw, max_item_chars);
        if !clean.is_empty() && seen.insert(clean.clone()) {
            out.push(clean);
        }
        true
    };
    if let Some(arr) = v.as_array() {
        for item in arr {
            if let Some(raw) = item.as_str()
                && !push_clean(raw)
            {
                break;
            }
        }
    } else if let Some(csv) = v.as_str() {
        for part in csv.split(',') {
            if !push_clean(part) {
                break;
            }
        }
    }
    out
}

fn strip_nested_nulls(v: &Value) -> Value {
    match v {
        Value::Array(arr) => Value::Array(arr.iter().filter(|x| !x.is_null()).map(strip_nested_nulls).collect()),
        Value::Object(map) => Value::Object(
            map.iter().filter(|(_, x)| !x.is_null()).map(|(k, x)| (k.clone(), strip_nested_nulls(x))).collect(),
        ),
        other => other.clone(),
    }
}

fn probe_field<T: DeserializeOwned>(key: &str, val: Value) -> bool {
    let mut m = Map::with_capacity(1);
    m.insert(key.to_string(), val);
    serde_json::from_value::<T>(Value::Object(m)).is_ok()
}

fn clean_field<T: DeserializeOwned>(key: &str, val: Value) -> Option<Value> {
    if probe_field::<T>(key, val.clone()) {
        return Some(val);
    }
    match val {
        Value::String(s) => {
            let lc = Value::String(s.trim().to_ascii_lowercase());
            probe_field::<T>(key, lc.clone()).then_some(lc)
        }
        Value::Array(arr) => {
            let kept: Vec<Value> = arr
                .into_iter()
                .filter_map(|el| {
                    if probe_field::<T>(key, Value::Array(vec![el.clone()])) {
                        return Some(el);
                    }
                    let obj = el.as_object()?;
                    let sub: Object = obj
                        .iter()
                        .filter_map(|(sk, sv)| {
                            let one = Value::Object(Map::from_iter([(sk.clone(), sv.clone())]));
                            if probe_field::<T>(key, Value::Array(vec![one])) {
                                Some((sk.clone(), sv.clone()))
                            } else if let Some(s) = sv.as_str() {
                                let lc = Value::String(s.trim().to_ascii_lowercase());
                                let one_lc = Value::Object(Map::from_iter([(sk.clone(), lc.clone())]));
                                probe_field::<T>(key, Value::Array(vec![one_lc])).then(|| (sk.clone(), lc))
                            } else {
                                None
                            }
                        })
                        .collect();
                    let cleaned = Value::Object(sub);
                    probe_field::<T>(key, Value::Array(vec![cleaned.clone()])).then_some(cleaned)
                })
                .collect();
            probe_field::<T>(key, Value::Array(kept.clone())).then_some(Value::Array(kept))
        }
        Value::Object(map) => {
            let kept: Object = map
                .into_iter()
                .filter(|(mk, mv)| probe_field::<T>(key, Value::Object(Map::from_iter([(mk.clone(), mv.clone())]))))
                .collect();
            probe_field::<T>(key, Value::Object(kept.clone())).then_some(Value::Object(kept))
        }
        _ => None,
    }
}

#[cold]
fn recover_json_object<T: DeserializeOwned>(raw: &Object) -> Option<T> {
    let cleaned = match strip_nested_nulls(&Value::Object(raw.clone())) {
        Value::Object(m) => m,
        _ => return None,
    };
    if let Ok(parsed) = serde_json::from_value(Value::Object(cleaned.clone())) {
        return Some(parsed);
    }
    let out: Object = cleaned
        .into_iter()
        .filter_map(|(k, val)| clean_field::<T>(&k, val).map(|c| (k, c)))
        .collect();
    serde_json::from_value(Value::Object(out)).ok()
}

/// Parses `v` as `T`, tolerating `null`s, nested `null`s, uppercase enums, and invalid individual fields.
pub(crate) fn from_json_lenient<T: DeserializeOwned>(v: &Value) -> Option<T> {
    let raw = v.as_object()?;
    serde_json::from_value(v.clone()).ok().or_else(|| recover_json_object(raw))
}

/// Builds a canonical `{"ok": false, "error": ...}` JSON payload.
pub(crate) fn err_json(msg: impl AsRef<str>) -> Value {
    json!({"ok": false, "error": msg.as_ref()})
}

/// Returns trimmed single-line text capped to `max` chars, or `None` when empty/non-string.
pub(crate) fn clean_opt_line(v: &Value, max: usize) -> Option<String> {
    opt_str(v).map(|s| sanitize_single_line(&s, max)).nonempty()
}

/// Combined byte length of all keys and values in a notepad map.
pub(crate) fn notepad_bytes(map: &BTreeMap<String, String>) -> usize {
    map.iter().map(|(k, v)| k.len() + v.len()).sum()
}

/// Overwrites `slot` when `body[key]` is a JSON boolean.
pub(crate) fn set_bool(body: &Value, key: &str, slot: &mut bool) {
    if let Some(b) = body.get(key).and_then(Value::as_bool) {
        *slot = b;
    }
}

/// Overwrites `slot` with trimmed optional text when `body` contains `key`.
pub(crate) fn set_opt_str(body: &Value, key: &str, slot: &mut Option<String>) {
    if let Some(v) = body.get(key) {
        *slot = opt_str(v);
    }
}

/// Overwrites `slot` with clamped `u32` when `body[key]` is an unsigned integer.
pub(crate) fn set_u32_cap(body: &Value, key: &str, max: u64, slot: &mut u32) {
    if let Some(n) = body.get(key).and_then(Value::as_u64) {
        *slot = n.min(max) as u32;
    }
}

/// Lightweight event-driven directory watcher (`inotify` on Linux; `None` fallback on other platforms).
pub(crate) struct DirNotify {
    #[cfg(target_os = "linux")]
    fd: libc::c_int,
}

impl DirNotify {
    #[cfg(target_os = "linux")]
    pub(crate) fn new() -> Option<Self> {
        let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        (fd >= 0).then_some(Self { fd })
    }

    #[cfg(not(target_os = "linux"))]
    pub(crate) fn new() -> Option<Self> {
        None
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn add_dir(&self, dir: &Path) -> bool {
        use std::os::unix::ffi::OsStrExt;
        let Ok(c_path) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else { return false };
        let mask = libc::IN_CLOSE_WRITE
            | libc::IN_MODIFY
            | libc::IN_MOVED_TO
            | libc::IN_MOVED_FROM
            | libc::IN_CREATE
            | libc::IN_DELETE
            | libc::IN_DELETE_SELF
            | libc::IN_MOVE_SELF;
        unsafe { libc::inotify_add_watch(self.fd, c_path.as_ptr(), mask) >= 0 }
    }

    #[cfg(not(target_os = "linux"))]
    pub(crate) fn add_dir(&self, _dir: &Path) -> bool {
        false
    }

    /// Non-blocking check: drains all queued events and returns `true` if any change or overflow occurred.
    #[cfg(target_os = "linux")]
    pub(crate) fn poll_dirty(&self) -> bool {
        let mut buf = [0u8; 4096];
        let mut dirty = false;
        loop {
            let n = unsafe { libc::read(self.fd, buf.as_mut_ptr().cast(), buf.len()) };
            if n > 0 {
                dirty = true;
            } else if n == 0 {
                break;
            } else {
                match io::Error::last_os_error().raw_os_error() {
                    Some(e) if e == libc::EAGAIN || e == libc::EWOULDBLOCK => break,
                    Some(e) if e == libc::EINTR => continue,
                    _ => return true,
                }
            }
        }
        dirty
    }

    #[cfg(not(target_os = "linux"))]
    pub(crate) fn poll_dirty(&self) -> bool {
        true
    }

    /// Block up to `timeout` waiting for any filesystem event (returns `true` if an event fired).
    #[cfg(target_os = "linux")]
    pub(crate) fn wait(&self, timeout: Duration) -> bool {
        let mut pfd = libc::pollfd { fd: self.fd, events: libc::POLLIN, revents: 0 };
        let ms = timeout.as_millis().min(i32::MAX as u128) as libc::c_int;
        let rc = unsafe { libc::poll(&mut pfd, 1, ms) };
        if rc > 0 {
            self.poll_dirty()
        } else {
            false
        }
    }

    #[cfg(not(target_os = "linux"))]
    pub(crate) fn wait(&self, timeout: Duration) -> bool {
        sleep(timeout);
        true
    }
}

#[cfg(target_os = "linux")]
impl Drop for DirNotify {
    fn drop(&mut self) {
        unsafe { libc::close(self.fd); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};
    use serde_json::json;
    use std::fs::OpenOptions;

    str_enum! {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        enum SampleMode {
            Fast => "fast" | "f",
            #[default]
            Normal => "normal",
            FullCheck => "full_check",
        }
    }

    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    struct SampleDoc {
        count: u32,
        items: Vec<String>,
    }

    #[test]
    fn str_enum_roundtrips() {
        assert_eq!(SampleMode::Fast.as_str(), "fast");
        assert_eq!(SampleMode::parse("f"), Some(SampleMode::Fast));
        assert_eq!(SampleMode::parse("  FULL_CHECK "), Some(SampleMode::FullCheck));
        assert_eq!(SampleMode::parse("unknown"), None);
        assert_eq!(SampleMode::FullCheck.to_string(), "full_check");
    }

    #[test]
    fn atomic_write_respects_0600_and_corrupt_backup() {
        let dir = paths::test_dir("store-util-atomic");
        let path = dir.join("doc.json");
        let doc = SampleDoc { count: 7, items: vec!["a".into()] };
        atomic_write_json(&path, &doc, true).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let loaded: SampleDoc = read_json_or_default(&path);
        assert_eq!(loaded, doc);

        fs::write(&path, b"{not valid json").unwrap();
        let raw = fs::read(&path).unwrap();
        assert_eq!(read_json_or_default::<SampleDoc>(&path), SampleDoc::default());
        let bad = backup_corrupt_bytes(&path, &raw, true);
        assert!(bad.exists());
        assert_eq!(fs::read(&bad).unwrap(), b"{not valid json");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&bad).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn json_store_updates_and_detects_external_edits() {
        let dir = paths::test_dir("store-util-cache");
        let path = dir.join("state.json");
        assert!(!FileSig::of(&path).exists);

        let initial = SampleDoc { count: 42, items: vec!["alpha".into()] };
        atomic_write_json(&path, &initial, false).unwrap();
        let sig1 = FileSig::of(&path);
        assert!(sig1.exists);
        let loaded: SampleDoc = read_json_or_default(&path);
        assert_eq!((loaded.count, loaded.items), (42, vec!["alpha".to_string()]));

        // External rewrite changes length/inode and must update FileSig immediately.
        let replacement = SampleDoc { count: 99, items: vec!["beta".into(), "gamma".into()] };
        atomic_write_json(&path, &replacement, false).unwrap();
        let sig2 = FileSig::of(&path);
        assert_ne!(sig1, sig2);
        assert_eq!(read_json_or_default::<SampleDoc>(&path).count, 99);

        // In-place overwrite updates content readable by read_json_or_default.
        let mut f = OpenOptions::new().write(true).open(&path).unwrap();
        f.write_all(br#"{"count":11,"items":["beta","gamma"]}"#).unwrap();
        drop(f);
        assert_eq!(read_json_or_default::<SampleDoc>(&path).count, 11);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn string_and_json_helpers_work() {
        assert_eq!(clamp_chars("héllo world", 5), "héllo");
        assert_eq!(clamp_chars("abc", 0), "");
        assert_eq!(sanitize_single_line("  hi\n\tthere  ", 8), "hithere");
        let obj = json!({"a": "  ok  ", "empty": "   "});
        assert_eq!(trim_opt(&obj, "a").as_deref(), Some("ok"));
        assert_eq!(trim_opt(&obj, "empty"), None);
        assert!(req_str(&obj, "missing").is_err());
        assert_eq!(
            parse_string_list(&json!(" foo, bar, foo , baz "), 2, 10),
            vec!["foo", "bar"]
        );
        assert_eq!(
            parse_string_list(&json!([" x ", "y\n", "x"]), 5, 10),
            vec!["x", "y"]
        );
    }

    #[test]
    fn from_json_lenient_recovers_partial_and_nested_records() {
        #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(default)]
        struct NestedEntry {
            id: String,
            label: String,
        }

        #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(default)]
        struct RecoverDoc {
            count: u32,
            items: Vec<String>,
            mode: SampleMode,
            nested: Vec<NestedEntry>,
            meta: BTreeMap<String, String>,
        }

        let doc: RecoverDoc = from_json_lenient(&json!({
            "count": "bad",
            "mode": "FULL_CHECK",
            "items": ["ok", 99, null, "two"],
            "nested": [
                {"id": "n1", "label": null},
                {"id": "n2", "label": 123},
                "junk"
            ],
            "meta": {"keep": "yes", "drop": 42}
        }))
        .unwrap();
        assert_eq!(doc.count, 0);
        assert_eq!(doc.mode, SampleMode::FullCheck);
        assert_eq!(doc.items, vec!["ok", "two"]);
        assert_eq!(
            doc.nested,
            vec![
                NestedEntry { id: "n1".into(), label: String::new() },
                NestedEntry { id: "n2".into(), label: String::new() },
            ]
        );
        assert_eq!(doc.meta.get("keep").map(String::as_str), Some("yes"));
        assert!(!doc.meta.contains_key("drop"));
    }
}
