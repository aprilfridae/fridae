//! Shared persistence, JSON validation, and string-enum helpers used across backend stores.

use std::{
    collections::HashSet,
    ffi::OsString,
    fs,
    io::{BufReader, BufWriter, ErrorKind, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex, RwLock,
        atomic::{AtomicU64, Ordering},
    },
    time::SystemTime,
};

use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::paths;

/// Generates `as_str`, `parse`, `Display`, `to_json`, and `from_json` for string-backed enums.
#[macro_export]
macro_rules! str_enum {
    (
        $(#[$meta:meta])*
        $vis:vis enum $Name:ident {
            $($(#[$vmeta:meta])* $Variant:ident => $str:literal),* $(,)?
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
                    $($str => Some(Self::$Variant),)*
                    _ => None,
                }
            }

            /// Serializes this variant as a JSON string value.
            #[allow(dead_code)]
            pub fn to_json(&self) -> serde_json::Value {
                serde_json::Value::String(self.as_str().to_string())
            }

            /// Deserializes this variant from a JSON string value.
            #[allow(dead_code)]
            pub fn from_json(v: &serde_json::Value) -> Option<Self> {
                v.as_str().and_then(Self::parse)
            }
        }

        impl std::fmt::Display for $Name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

#[allow(clippy::too_many_arguments)]
fn write_json_inner<T: Serialize>(path: &Path, val: &T, private: bool, pretty: bool) -> Result<(), String> {
    paths::write_atomic_with(path, private, false, |file| {
        let mut bw = BufWriter::new(file);
        if pretty {
            serde_json::to_writer_pretty(&mut bw, val)
        } else {
            serde_json::to_writer(&mut bw, val)
        }
        .map_err(|e| std::io::Error::new(ErrorKind::InvalidData, e))?;
        bw.flush()
    })
    .map_err(|e| format!("write {} failed: {e}", path.display()))
}

/// Atomically serializes `val` as compact JSON to `path` (with `0o600` permissions when `private` is true).
pub fn atomic_write_json<T: Serialize>(path: &Path, val: &T, private: bool) -> Result<(), String> {
    write_json_inner(path, val, private, false)
}

/// Atomically serializes `val` as pretty-printed JSON to `path` (with `0o600` permissions when `private` is true).
pub fn atomic_write_json_pretty<T: Serialize>(path: &Path, val: &T, private: bool) -> Result<(), String> {
    write_json_inner(path, val, private, true)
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
struct FileSig {
    exists: bool,
    len: u64,
    mtime: Option<SystemTime>,
    ino: u64,
}

impl FileSig {
    fn of(path: &Path) -> Self {
        match fs::metadata(path) {
            Ok(meta) => {
                #[cfg(unix)]
                let ino = std::os::unix::fs::MetadataExt::ino(&meta);
                #[cfg(not(unix))]
                let ino = 0;
                Self {
                    exists: true,
                    len: meta.len(),
                    mtime: meta.modified().ok(),
                    ino,
                }
            }
            Err(_) => Self {
                exists: false,
                len: 0,
                mtime: None,
                ino: 0,
            },
        }
    }

    /// True if mtime lacks sub-second precision and is recent enough that a same-second external write could collide.
    fn coarse_and_recent(self) -> bool {
        let Some(mtime) = self.mtime else {
            return false;
        };
        let subsec = mtime
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        if subsec != 0 {
            return false;
        }
        SystemTime::now()
            .duration_since(mtime)
            .is_ok_and(|age| age.as_secs() < 2)
    }
}

struct CachedStore<T> {
    sig: FileSig,
    revision: u64,
    val: T,
}

/// Thread-safe cached JSON document store backed by atomic writes and external-modification checks.
pub struct JsonStore<T> {
    path: PathBuf,
    private: bool,
    pretty: bool,
    write_mu: Mutex<()>,
    revision: AtomicU64,
    cache: RwLock<Option<CachedStore<T>>>,
}

impl<T: Serialize + DeserializeOwned + Default + Clone> JsonStore<T> {
    /// Creates a store handle bound to `path`. When `private` is true, writes enforce `0o600` on Unix.
    pub fn new(path: PathBuf, private: bool) -> Self {
        Self {
            path,
            private,
            pretty: false,
            write_mu: Mutex::new(()),
            revision: AtomicU64::new(0),
            cache: RwLock::new(None),
        }
    }

    /// Configures pretty-printed JSON output for subsequent updates.
    #[allow(dead_code)]
    pub fn with_pretty(mut self, pretty: bool) -> Self {
        self.pretty = pretty;
        self
    }

    /// Returns the backing file path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the monotonic cache invalidation/update revision counter.
    pub fn generation(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    /// Drops any in-memory cached snapshot so the next access reloads from disk.
    pub fn invalidate(&self) {
        self.revision.fetch_add(1, Ordering::AcqRel);
        let mut guard = self.cache.write().unwrap_or_else(|e| e.into_inner());
        *guard = None;
    }

    fn load_from_disk(&self) -> T {
        let Ok(bytes) = fs::read(&self.path) else {
            return T::default();
        };
        match serde_json::from_slice::<T>(&bytes) {
            Ok(v) => v,
            Err(_) => {
                if !bytes.trim_ascii().is_empty() {
                    backup_corrupt_bytes(&self.path, &bytes, self.private);
                }
                T::default()
            }
        }
    }

    fn cache_matches(cached: &CachedStore<T>, sig: FileSig) -> bool {
        if cached.sig != sig {
            return false;
        }
        // In test environments on coarse 1s filesystems, reload within the 2s ambiguity window.
        !(cfg!(test) && sig.exists && sig.coarse_and_recent())
    }

    /// Reads the current snapshot under a shared lock, reloading from disk only when invalidated or externally modified.
    pub fn read<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let sig = FileSig::of(&self.path);
        {
            let guard = self.cache.read().unwrap_or_else(|e| e.into_inner());
            if let Some(cached) = guard.as_ref()
                && Self::cache_matches(cached, sig)
            {
                return f(&cached.val);
            }
        }
        let rev_before = self.revision.load(Ordering::Acquire);
        let val = self.load_from_disk();
        let disk_sig = FileSig::of(&self.path);
        let mut guard = self.cache.write().unwrap_or_else(|e| e.into_inner());
        if self.revision.load(Ordering::Acquire) == rev_before {
            *guard = Some(CachedStore {
                sig: disk_sig,
                revision: rev_before,
                val,
            });
            return f(&guard.as_ref().expect("just inserted").val);
        }
        drop(guard);
        let fresh = self.load_from_disk();
        f(&fresh)
    }

    /// Serializes a read-modify-write cycle without holding `cache` across disk I/O.
    pub fn update<R>(&self, f: impl FnOnce(&mut T) -> Result<R, String>) -> Result<R, String> {
        let _write_guard = self.write_mu.lock().unwrap_or_else(|e| e.into_inner());
        let sig = FileSig::of(&self.path);
        let mut working = {
            let guard = self.cache.read().unwrap_or_else(|e| e.into_inner());
            match guard.as_ref() {
                Some(cached) if Self::cache_matches(cached, sig) => cached.val.clone(),
                _ => {
                    drop(guard);
                    self.load_from_disk()
                }
            }
        };
        let res = f(&mut working)?;
        write_json_inner(&self.path, &working, self.private, self.pretty)?;
        let new_sig = FileSig::of(&self.path);
        let next_rev = self.revision.fetch_add(1, Ordering::AcqRel) + 1;
        let mut guard = self.cache.write().unwrap_or_else(|e| e.into_inner());
        *guard = Some(CachedStore {
            sig: new_sig,
            revision: next_rev,
            val: working,
        });
        Ok(res)
    }
}

/// Truncates `s` to at most `max` Unicode scalar values without splitting UTF-8 codepoints.
pub fn clamp_chars(s: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    match s.char_indices().nth(max) {
        Some((idx, _)) => s[..idx].to_string(),
        None => s.to_string(),
    }
}

/// Strips control characters, trims whitespace, and truncates to `max_chars` Unicode scalar values.
pub fn sanitize_single_line(raw: &str, max_chars: usize) -> String {
    let cleaned: String = raw.chars().filter(|c| !c.is_control()).collect();
    let trimmed = cleaned.trim();
    clamp_chars(trimmed, max_chars).trim().to_string()
}

/// Returns a trimmed, non-empty string if `v` is a JSON string.
pub fn opt_str(v: &Value) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// Extracts and trims non-empty string field `k` from JSON object `v`.
pub fn trim_opt(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(opt_str)
}

/// Extracts required non-empty trimmed string field `k` from JSON object `v`.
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
            Fast => "fast",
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
        assert_eq!(SampleMode::parse("  FULL_CHECK "), Some(SampleMode::FullCheck));
        assert_eq!(SampleMode::parse("unknown"), None);
        assert_eq!(SampleMode::FullCheck.to_string(), "full_check");
        assert_eq!(SampleMode::from_json(&SampleMode::Fast.to_json()), Some(SampleMode::Fast));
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
        let store = JsonStore::<SampleDoc>::new(path.clone(), true);
        let fallback = store.read(|d| d.clone());
        assert_eq!(fallback, SampleDoc::default());
        let bad = PathBuf::from(format!("{}.bad", path.display()));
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
        let store = JsonStore::<SampleDoc>::new(path.clone(), false);
        assert_eq!(store.read(|d| d.count), 0);

        store
            .update(|d| {
                d.count = 42;
                d.items.push("alpha".into());
                Ok(())
            })
            .unwrap();
        assert_eq!(store.read(|d| (d.count, d.items.clone())), (42, vec!["alpha".to_string()]));
        let gen_after_update = store.generation();
        assert!(gen_after_update >= 1);

        // External rewrite changes length/inode/mtime and must be observed immediately.
        let replacement = SampleDoc { count: 99, items: vec!["beta".into(), "gamma".into()] };
        atomic_write_json(&path, &replacement, false).unwrap();
        assert_eq!(store.read(|d| d.count), 99);

        // Explicit invalidation refreshes even an in-place same-length overwrite.
        let mut f = OpenOptions::new().write(true).open(&path).unwrap();
        f.write_all(br#"{"count":11,"items":["beta","gamma"]}"#).unwrap();
        drop(f);
        store.invalidate();
        assert_eq!(store.read(|d| d.count), 11);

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
}
