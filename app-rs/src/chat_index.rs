//! Past-chat search: BM25 ranked index over saved chats (docs/superpowers/specs/2026-12-02-learning-loop-design.md §6).
//! Indexes user/AI messages, tool steps, tool output tails, and chat titles (2x weight) into per-chat JSON caches
//! under `work/chat-index/<id>.json`, refreshed on save (5s debounce) and directory stat checks on search.

use crate::{paths, store_util::{Fx, FxMap}};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    hash::Hasher,
    ops::ControlFlow,
    path::{Path, PathBuf},
    sync::{Condvar, LazyLock, Mutex, MutexGuard, Once},
    time::{Duration, Instant, UNIX_EPOCH},
};

const K1: f64 = 1.2;
const B: f64 = 0.75;
const TITLE_BOOST: f64 = 2.0;
const SECOND_BEST: f64 = 0.3;
const DEBOUNCE: Duration = Duration::from_secs(5);
const TOOL_OUT_CHARS: usize = 2_000;
/// Maximum snippet length in characters.
pub const SNIPPET_CHARS: usize = 200;
const AROUND: usize = 3;
const AROUND_CHARS: usize = 1_500;
const MAX_TERMS: usize = 32;
const CACHE_VERSION: u64 = 4;
const TITLE_INDEX: u32 = u32::MAX;
const SHARDS: usize = 16;

#[cfg(target_os = "linux")]
struct DirWatch {
    fd: libc::c_int,
}

#[cfg(target_os = "linux")]
enum WatchDelta {
    Clean,
    FullRescan,
    Changed(Vec<String>),
}

#[cfg(target_os = "linux")]
impl DirWatch {
    fn new(dir: &Path) -> Option<Self> {
        use std::os::unix::ffi::OsStrExt;
        let c_path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
        let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if fd < 0 { return None; }
        let watch = Self { fd };
        let mask = libc::IN_CLOSE_WRITE | libc::IN_MODIFY | libc::IN_MOVED_TO | libc::IN_MOVED_FROM
            | libc::IN_CREATE | libc::IN_DELETE | libc::IN_DELETE_SELF | libc::IN_MOVE_SELF;
        if unsafe { libc::inotify_add_watch(fd, c_path.as_ptr(), mask) } < 0 { return None; }
        Some(watch)
    }

    fn drain(&self) -> WatchDelta {
        #[repr(C, align(8))]
        struct EvBuf([u8; 4096]);
        let mut buf = EvBuf([0u8; 4096]);
        let mut changed: Vec<String> = Vec::new();
        let hdr = std::mem::size_of::<libc::inotify_event>();
        loop {
            let n = unsafe { libc::read(self.fd, buf.0.as_mut_ptr().cast(), buf.0.len()) };
            if n < 0 {
                match std::io::Error::last_os_error().raw_os_error() {
                    Some(e) if e == libc::EAGAIN || e == libc::EWOULDBLOCK => break,
                    Some(e) if e == libc::EINTR => continue,
                    _ => return WatchDelta::FullRescan,
                }
            }
            let n = n as usize;
            if n == 0 { break; }
            let mut off = 0usize;
            while off + hdr <= n {
                let ev = unsafe { std::ptr::read_unaligned(buf.0.as_ptr().add(off).cast::<libc::inotify_event>()) };
                let next = off + hdr + ev.len as usize;
                if (ev.mask & (libc::IN_Q_OVERFLOW | libc::IN_DELETE_SELF | libc::IN_MOVE_SELF | libc::IN_IGNORED | libc::IN_UNMOUNT)) != 0 {
                    return WatchDelta::FullRescan;
                }
                if ev.len > 0 && next <= n {
                    let raw = &buf.0[off + hdr..next];
                    let nul = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
                    if let Ok(name) = std::str::from_utf8(&raw[..nul])
                        && let Some(id) = name.strip_suffix(".json")
                        && id_ok(id)
                        && !changed.iter().any(|x| x == id)
                    {
                        changed.push(id.to_string());
                    }
                }
                off = next;
            }
        }
        if changed.is_empty() { WatchDelta::Clean } else { WatchDelta::Changed(changed) }
    }
}

#[cfg(target_os = "linux")]
impl Drop for DirWatch {
    fn drop(&mut self) { unsafe { libc::close(self.fd); } }
}

/// Whose words are searched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role { User, Ai, Any }

/// One search query.
#[derive(Clone, Debug)]
pub struct Query {
    pub text: String,
    /// One project (`Some(None)`: chats with no project), or every chat (`None`).
    pub project: Option<Option<String>>,
    pub role: Role,
    pub since: Option<u64>,
    pub until: Option<u64>,
    pub include_helpers: bool,
    pub exclude: Vec<String>,
    pub limit: usize,
}

impl Query {
    pub fn new(text: &str) -> Query {
        Query { text: text.into(), project: None, role: Role::Any, since: None, until: None, include_helpers: false, exclude: Vec::new(), limit: 10 }
    }
}

/// One matching chat hit.
#[derive(Clone, Debug)]
pub struct Hit {
    pub chat: String,
    pub title: String,
    pub project: Option<String>,
    pub at: u64,
    pub index: usize,
    pub snippet: String,
    pub around: Option<Vec<Value>>,
    pub kind: &'static str,
    pub archived: bool,
    pub helper: bool,
    /// Matched words in `snippet`, as `[start, end)` in UTF-16 code units.
    pub marks: Vec<[usize; 2]>,
    pub score: f64,
    pub updated: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind { Title, User, Text, Tool, ToolOut }

impl Kind {
    fn code(self) -> u64 { self as u64 }
    fn of(code: u64) -> Option<Kind> { [Kind::Title, Kind::User, Kind::Text, Kind::Tool, Kind::ToolOut].get(code as usize).copied() }
    fn name(self) -> &'static str { ["title", "user", "text", "tool", "tool_out"][self as usize] }
    fn is_for(self, role: Role) -> bool {
        match role {
            Role::Any => true,
            Role::User => self == Kind::User,
            Role::Ai => matches!(self, Kind::Text | Kind::Tool | Kind::ToolOut),
        }
    }
}

// ------------------------------------------------------------------------------------------------------- words

fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3040..=0x30FF | 0x31F0..=0x31FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF
        | 0xF900..=0xFAFF | 0xAC00..=0xD7AF | 0x1100..=0x11FF | 0x20000..=0x2FFFF)
}

fn is_hex_noise(word: &str) -> bool {
    word.len() >= 7 && word.bytes().all(|b| b.is_ascii_hexdigit())
        && (word.len() >= 12 || (word.bytes().any(|b| b.is_ascii_digit()) && word.bytes().any(|b| matches!(b, b'a'..=b'f'))))
}

fn finish_word_str(word: &str) -> Option<&str> {
    if word.is_empty() || is_hex_noise(word) { return None; }
    if word.chars().nth(1).is_none() && !word.chars().all(char::is_numeric) { return None; }
    let n = if word.is_ascii() { word.len() } else { word.chars().count() };
    Some(if n > 4 && word.ends_with('s') { &word[..word.len() - 1] } else { word })
}

fn emit_ascii_word(
    word_at: usize,
    end: usize,
    wlen: &mut usize,
    buf: &[u8; 128],
    overflow: &mut String,
    visit: &mut impl FnMut(&str, usize, usize) -> ControlFlow<()>,
) -> bool {
    if !overflow.is_empty() {
        let brk = finish_word_str(overflow).is_some_and(|t| visit(t, word_at, end).is_break());
        overflow.clear();
        *wlen = 0;
        return brk;
    }
    if *wlen > 0 {
        let brk = std::str::from_utf8(&buf[..*wlen])
            .ok()
            .and_then(finish_word_str)
            .is_some_and(|t| visit(t, word_at, end).is_break());
        *wlen = 0;
        return brk;
    }
    false
}

fn for_each_span(s: &str, mut visit: impl FnMut(&str, usize, usize) -> ControlFlow<()>) {
    let bytes = s.as_bytes();
    if s.is_ascii() {
        let (mut buf, mut wlen, mut overflow) = ([0u8; 128], 0usize, String::new());
        let (mut word_at, mut prev_ascii) = (0usize, None::<u8>);
        for (i, &b) in bytes.iter().enumerate() {
            if b.is_ascii_alphanumeric() {
                let next_lower = bytes.get(i + 1).is_some_and(u8::is_ascii_lowercase);
                if (wlen > 0 || !overflow.is_empty())
                    && b.is_ascii_uppercase()
                    && prev_ascii.is_some_and(|p| p.is_ascii_lowercase() || (p.is_ascii_uppercase() && next_lower))
                    && emit_ascii_word(word_at, i, &mut wlen, &buf, &mut overflow, &mut visit)
                {
                    return;
                }
                if wlen == 0 && overflow.is_empty() { word_at = i; }
                let lc = b.to_ascii_lowercase();
                if !overflow.is_empty() {
                    overflow.push(lc as char);
                } else if wlen < buf.len() {
                    buf[wlen] = lc;
                    wlen += 1;
                } else {
                    overflow.push_str(std::str::from_utf8(&buf[..wlen]).unwrap_or(""));
                    overflow.push(lc as char);
                }
                prev_ascii = Some(b);
            } else {
                if emit_ascii_word(word_at, i, &mut wlen, &buf, &mut overflow, &mut visit) {
                    return;
                }
                prev_ascii = None;
            }
        }
        emit_ascii_word(word_at, bytes.len(), &mut wlen, &buf, &mut overflow, &mut visit);
        return;
    }
    let (mut word, mut word_at, mut prev_ascii) = (String::new(), 0usize, None::<u8>);
    let mut cjk: Vec<(usize, char)> = Vec::new();
    macro_rules! flush_word {
        ($end:expr) => {
            if !word.is_empty() {
                if let Some(t) = finish_word_str(&word) && visit(t, word_at, $end).is_break() { return; }
                word.clear();
            }
        };
    }
    macro_rules! flush_cjk {
        () => {
            if cjk.len() == 1 {
                let mut buf = [0u8; 4];
                let slice = cjk[0].1.encode_utf8(&mut buf);
                if visit(slice, cjk[0].0, cjk[0].0 + slice.len()).is_break() { return; }
            } else if cjk.len() >= 2 {
                let mut buf = [0u8; 8];
                for w in cjk.windows(2) {
                    let l0 = w[0].1.encode_utf8(&mut buf).len();
                    let l1 = w[1].1.encode_utf8(&mut buf[l0..]).len();
                    if visit(std::str::from_utf8(&buf[..l0 + l1]).unwrap_or(""), w[0].0, w[1].0 + l1).is_break() { return; }
                }
            }
            cjk.clear();
        };
    }

    for (i, c) in s.char_indices() {
        if c.is_ascii_alphanumeric() {
            flush_cjk!();
            let b = c as u8;
            let next_lower = bytes.get(i + 1).is_some_and(u8::is_ascii_lowercase);
            if !word.is_empty() && b.is_ascii_uppercase() && prev_ascii.is_some_and(|p| p.is_ascii_lowercase() || (p.is_ascii_uppercase() && next_lower)) {
                flush_word!(i);
            }
            if word.is_empty() { word_at = i; }
            word.push(c.to_ascii_lowercase());
            prev_ascii = Some(b);
        } else if !c.is_ascii() && is_cjk(c) {
            flush_word!(i);
            cjk.push((i, c));
            prev_ascii = None;
        } else if !c.is_ascii() && c.is_alphanumeric() {
            flush_cjk!();
            if word.is_empty() { word_at = i; }
            word.extend(c.to_lowercase());
            prev_ascii = None;
        } else {
            flush_word!(i);
            flush_cjk!();
            prev_ascii = None;
        }
    }
    flush_word!(s.len());
    flush_cjk!();
}

/// The words of `s` as indexed.
pub fn tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    for_each_span(s, |t, _, _| {
        out.push(t.to_string());
        ControlFlow::Continue(())
    });
    out
}

fn query_terms(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for_each_span(text, |t, _, _| {
        if !out.iter().any(|existing| existing == t) {
            out.push(t.to_string());
            if out.len() >= MAX_TERMS {
                return ControlFlow::Break(());
            }
        }
        ControlFlow::Continue(())
    });
    out
}

// ------------------------------------------------------------------------------------------------- one chat

fn unit_text(e: &Value) -> Option<(Kind, String)> {
    match e["kind"].as_str()? {
        "user" => Some((Kind::User, e["text"].as_str()?.into())),
        "text" => Some((Kind::Text, e["text"].as_str()?.into())),
        "tool" => {
            let label = e["label"].as_str().unwrap_or("");
            let detail = match &e["detail"] { Value::String(s) => s.clone(), Value::Null => String::new(), o => o.to_string() };
            let t = format!("{label} {detail}");
            (!t.trim().is_empty()).then_some((Kind::Tool, t))
        }
        "tool_out" => Some((Kind::ToolOut, e["tail"].as_str()?.chars().take(TOOL_OUT_CHARS).collect())),
        _ => None,
    }
}

fn event_ranges(b: &[u8]) -> Option<Vec<(usize, usize)>> {
    let ws = |mut i: usize| { while b.get(i).is_some_and(u8::is_ascii_whitespace) { i += 1; } i };
    let mut i = ws(0);
    if *b.get(i)? != b'{' { return None; }
    i += 1;
    loop {
        i = ws(i);
        match *b.get(i)? { b',' => { i += 1; continue; } b'"' => {} _ => return None }
        let key_at = i;
        i = skip_string(b, i)?;
        let key = &b[key_at..i];
        i = ws(i);
        if *b.get(i)? != b':' { return None; }
        i = ws(i + 1);
        if key != b"\"events\"" { i = skip_value(b, i)?; continue; }
        if *b.get(i)? != b'[' { return None; }
        i += 1;
        let mut out = Vec::new();
        loop {
            i = ws(i);
            match *b.get(i)? {
                b']' => return Some(out),
                b',' => i += 1,
                _ => { let at = i; i = skip_value(b, i)?; out.push((at, i)); }
            }
        }
    }
}

fn skip_string(b: &[u8], mut i: usize) -> Option<usize> {
    i += 1;
    loop {
        match *b.get(i)? { b'\\' => i += 2, b'"' => return Some(i + 1), _ => i += 1 }
    }
}

fn skip_value(b: &[u8], mut i: usize) -> Option<usize> {
    match *b.get(i)? {
        b'"' => skip_string(b, i),
        b'{' | b'[' => {
            let mut depth = 0usize;
            loop {
                match *b.get(i)? {
                    b'"' => i = skip_string(b, i)?,
                    b'{' | b'[' => { depth += 1; i += 1; }
                    b'}' | b']' => { depth -= 1; i += 1; if depth == 0 { return Some(i); } }
                    _ => i += 1,
                }
            }
        }
        _ => {
            while b.get(i).is_some_and(|c| !matches!(c, b',' | b'}' | b']') && !c.is_ascii_whitespace()) { i += 1; }
            Some(i)
        }
    }
}

struct Log { bytes: Vec<u8>, ranges: Vec<(usize, usize)> }

impl Log {
    fn read(path: &Path) -> Option<Log> {
        let bytes = fs::read(path).ok()?;
        let ranges = event_ranges(&bytes)?;
        Some(Log { bytes, ranges })
    }
    fn len(&self) -> usize { self.ranges.len() }
    fn get(&self, i: usize) -> Option<Value> {
        let (a, b) = *self.ranges.get(i)?;
        serde_json::from_slice(&self.bytes[a..b]).ok()
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Meta { title: String, project: Option<String>, updated: u64, archived: bool, helper: bool }

#[derive(Clone, Copy, Debug, PartialEq)]
struct UnitMeta { index: u32, kind: Kind, at: u64, len: u32 }

type Stamp = (u64, u64);

#[derive(Debug)]
struct Built {
    stamp: Stamp,
    meta: Meta,
    units: Vec<UnitMeta>,
    words: String,
    terms: Vec<Term>,
    posts: Vec<u32>,
    shards: Vec<u8>,
}

#[derive(Clone, Copy, Debug)]
struct Term { at: u32, end: u32, start: u32, len: u32 }

fn shard_of(word: &str) -> u8 {
    let mut h = Fx::default();
    h.write(word.as_bytes());
    (h.finish() % SHARDS as u64) as u8
}

fn pack(unit: u32, tf: u32) -> u32 { (unit << 8) | tf.min(255) }

fn created_of(id: &str) -> Option<u64> {
    let digits: String = id.strip_prefix('c')?.chars().take_while(char::is_ascii_digit).collect();
    (digits.len() >= 10).then(|| digits.parse::<u64>().ok().map(|ms| ms / 1000)).flatten()
}

fn title_of(d: &Value) -> String {
    d["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).unwrap_or("Chat").into()
}

fn build(id: &str, d: &Value, stamp: Stamp) -> Built {
    let updated = d["updated"].as_f64().unwrap_or(0.0).max(0.0) as u64;
    let meta = Meta {
        title: title_of(d),
        project: d["project"].as_str().filter(|p| !p.is_empty()).map(str::to_string),
        updated,
        archived: d["archived"] == true,
        helper: !d["parent"].is_null() || !d["role"].is_null() || !d["team"].is_null(),
    };
    let (mut units, mut by_word, mut tf) = (Vec::new(), FxMap::<String, Vec<u32>>::default(), FxMap::<String, u32>::default());
    let mut add = |units: &mut Vec<UnitMeta>, index: u32, kind: Kind, at: u64, text: &str| {
        let mut len = 0u32;
        for_each_span(text, |t, _, _| {
            len += 1;
            if let Some(n) = tf.get_mut(t) { *n += 1; } else { tf.insert(t.to_string(), 1); }
            ControlFlow::Continue(())
        });
        if len == 0 { return; }
        let u = units.len() as u32;
        for (t, n) in tf.drain() { by_word.entry(t).or_default().push(pack(u, n)); }
        units.push(UnitMeta { index, kind, at, len });
    };
    add(&mut units, TITLE_INDEX, Kind::Title, updated, &meta.title);
    let mut at = created_of(id).unwrap_or(updated);
    for (i, e) in d["events"].as_array().into_iter().flatten().enumerate() {
        if let Some(t) = e["t"].as_f64().filter(|t| *t > 0.0) { at = t as u64; }
        if let Some((kind, text)) = unit_text(e) { add(&mut units, i as u32, kind, at, &text); }
    }
    let (mut words, mut terms, mut posts, mut shards) = (String::new(), Vec::with_capacity(by_word.len()), Vec::new(), Vec::with_capacity(by_word.len()));
    for (w, list) in by_word {
        let at = words.len() as u32;
        words.push_str(&w);
        terms.push(Term { at, end: words.len() as u32, start: posts.len() as u32, len: list.len() as u32 });
        shards.push(shard_of(&w));
        posts.extend(list);
    }
    Built { stamp, meta, units, words, terms, posts, shards }
}

fn to_json(b: &Built) -> Value {
    use std::fmt::Write;
    let mut units = String::with_capacity(b.units.len() * 16);
    for u in &b.units { let _ = write!(units, "{}.{}.{}.{},", u.index, u.kind.code(), u.at, u.len); }
    let mut terms = String::with_capacity(b.words.len() + b.posts.len() * 6);
    for t in &b.terms {
        terms.push_str(&b.words[t.at as usize..t.end as usize]);
        terms.push(':');
        for p in &b.posts[t.start as usize..(t.start + t.len) as usize] { let _ = write!(terms, "{}.{},", p >> 8, p & 0xff); }
        terms.push(';');
    }
    json!({"v": CACHE_VERSION, "mtime": b.stamp.0, "len": b.stamp.1, "title": b.meta.title, "project": b.meta.project, "updated": b.meta.updated,
           "archived": b.meta.archived, "helper": b.meta.helper, "units": units, "terms": terms})
}

fn numbers(s: &[u8], out: &mut Vec<u64>) {
    out.clear();
    let (mut n, mut any) = (0u64, false);
    for &c in s {
        if c.is_ascii_digit() { n = n.wrapping_mul(10).wrapping_add((c - b'0') as u64); any = true; }
        else if any { out.push(n); n = 0; any = false; }
    }
    if any { out.push(n); }
}

fn from_json(v: &Value) -> Option<Built> {
    if v["v"].as_u64()? != CACHE_VERSION { return None; }
    let meta = Meta {
        title: v["title"].as_str()?.into(), project: v["project"].as_str().map(str::to_string),
        updated: v["updated"].as_u64()?, archived: v["archived"].as_bool()?, helper: v["helper"].as_bool()?,
    };
    let mut nums = Vec::new();
    numbers(v["units"].as_str()?.as_bytes(), &mut nums);
    if nums.len() % 4 != 0 { return None; }
    let units: Vec<_> = nums.chunks_exact(4).map(|c| Some(UnitMeta { index: c[0] as u32, kind: Kind::of(c[1])?, at: c[2], len: c[3] as u32 })).collect::<Option<_>>()?;
    let Value::String(words) = &v["terms"] else { return None };
    let bytes = words.as_bytes();
    let (mut terms, mut posts, mut shards, mut i) = (Vec::new(), Vec::new(), Vec::new(), 0usize);
    while i < bytes.len() {
        let at = i;
        while i < bytes.len() && bytes[i] != b':' { i += 1; }
        if i == at || i == bytes.len() { return None; }
        let (end, start) = (i, posts.len());
        i += 1;
        let (mut n, mut first, mut any) = (0u32, None::<u32>, false);
        while i < bytes.len() && bytes[i] != b';' {
            let c = bytes[i];
            if c.is_ascii_digit() { n = n.wrapping_mul(10).wrapping_add((c - b'0') as u32); any = true; }
            else if any {
                match first.take() {
                    None => first = Some(n),
                    Some(u) if (u as usize) < units.len() => posts.push(pack(u, n)),
                    Some(_) => return None,
                }
                (n, any) = (0, false);
            }
            i += 1;
        }
        if any || first.is_some() { return None; }
        i += 1;
        terms.push(Term { at: at as u32, end: end as u32, start: start as u32, len: (posts.len() - start) as u32 });
        shards.push(shard_of(&words[at..end]));
    }
    Some(Built { stamp: (v["mtime"].as_u64()?, v["len"].as_u64()?), meta, units, words: words.clone(), terms, posts, shards })
}

fn stamp_of_meta(m: &fs::Metadata) -> Option<Stamp> {
    if !m.is_file() { return None; }
    Some((m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos() as u64, m.len()))
}

fn stamp_of(path: &Path) -> Option<Stamp> {
    stamp_of_meta(&fs::metadata(path).ok()?)
}

fn stamp_of_entry(ent: &fs::DirEntry) -> Option<Stamp> {
    let m = ent.metadata().ok()?;
    if m.file_type().is_symlink() {
        return stamp_of(&ent.path());
    }
    stamp_of_meta(&m)
}

fn read_json(path: &Path) -> Option<Value> { serde_json::from_slice(&fs::read(path).ok()?).ok() }
fn id_ok(id: &str) -> bool { !id.is_empty() && id.len() <= 80 && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) }

// ------------------------------------------------------------------------------------------------- the index

struct Entry { id: String, stamp: Stamp, meta: Meta, units: Vec<UnitMeta>, posts: Vec<u32>, seen_gen: u64 }

#[derive(Clone, Copy)]
struct Block { slot: u32, start: u32, len: u32 }

const LOG_CACHE_MAX_ENTRIES: usize = 384;
const LOG_CACHE_MAX_BYTES: usize = 12 * 1024 * 1024;

struct CachedLog {
    stamp: Stamp,
    log: Log,
    decoded: FxMap<usize, Option<(Kind, String)>>,
    snippets: FxMap<usize, String>,
}

impl CachedLog {
    fn unit_at(&mut self, i: usize) -> Option<&(Kind, String)> {
        self.decoded
            .entry(i)
            .or_insert_with(|| self.log.get(i).and_then(|ev| unit_text(&ev)))
            .as_ref()
    }

    fn unit_snippet(&mut self, i: usize) -> Option<(Kind, &str)> {
        let kind = self.unit_at(i)?.0;
        if !self.snippets.contains_key(&i) {
            let cleaned = self.decoded.get(&i).and_then(|o| o.as_ref()).map(|(_, t)| clean_snippet_text(t)).unwrap_or_default();
            self.snippets.insert(i, cleaned);
        }
        Some((kind, self.snippets.get(&i).map(String::as_str).unwrap_or("")))
    }
}

#[derive(Default)]
struct LogCache {
    entries: FxMap<String, (u64, CachedLog)>,
    total_bytes: usize,
    tick: u64,
}

impl LogCache {
    fn get_or_load(&mut self, id: &str, stamp: Stamp, path: &Path) -> Option<&mut CachedLog> {
        self.tick = self.tick.wrapping_add(1);
        let now = self.tick;
        let hit = self.entries.get(id).is_some_and(|(_, c)| c.stamp == stamp);
        if hit {
            let entry = self.entries.get_mut(id).expect("checked present");
            entry.0 = now;
            return Some(&mut entry.1);
        }
        if let Some((_, old)) = self.entries.remove(id) {
            self.total_bytes = self.total_bytes.saturating_sub(old.log.bytes.len());
        }
        let log = Log::read(path)?;
        let sz = log.bytes.len();
        while !self.entries.is_empty()
            && (self.entries.len() >= LOG_CACHE_MAX_ENTRIES || self.total_bytes + sz > LOG_CACHE_MAX_BYTES)
        {
            let victim = self
                .entries
                .iter()
                .min_by_key(|(_, (used, _))| *used)
                .map(|(k, _)| k.clone());
            let Some(k) = victim else { break };
            if let Some((_, evicted)) = self.entries.remove(&k) {
                self.total_bytes = self.total_bytes.saturating_sub(evicted.log.bytes.len());
            }
        }
        self.total_bytes += sz;
        self.entries.insert(id.to_string(), (now, CachedLog { stamp, log, decoded: FxMap::default(), snippets: FxMap::default() }));
        self.entries.get_mut(id).map(|(_, c)| c)
    }

    fn remove(&mut self, id: &str) {
        if let Some((_, old)) = self.entries.remove(id) {
            self.total_bytes = self.total_bytes.saturating_sub(old.log.bytes.len());
        }
    }
}

fn load_or_build(chats_dir: &Path, cache_dir: &Path, id: &str, stamp: Stamp, force: bool) -> Option<Built> {
    let cache = cache_dir.join(format!("{id}.json"));
    if !force
        && let Some(b) = read_json(&cache).and_then(|v| from_json(&v)).filter(|b| b.stamp == stamp)
    {
        return Some(b);
    }
    let path = chats_dir.join(format!("{id}.json"));
    let d = read_json(&path).filter(Value::is_object)?;
    let b = build(id, &d, stamp_of(&path).unwrap_or(stamp));
    let _ = paths::write_atomic_file(&cache, to_json(&b).to_string().as_bytes(), false);
    Some(b)
}

fn worker_threads(count: usize) -> usize {
    if count < 16 { 1 } else { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).clamp(1, 8) }
}

fn load_many(chats_dir: &Path, cache_dir: &Path, todo: Vec<(String, Stamp)>) -> Vec<(String, Option<Built>)> {
    let threads = worker_threads(todo.len());
    if threads == 1 {
        return todo.into_iter().map(|(id, st)| { let b = load_or_build(chats_dir, cache_dir, &id, st, false); (id, b) }).collect();
    }
    let per = todo.len().div_ceil(threads);
    std::thread::scope(|sc| {
        let handles: Vec<_> = todo.chunks(per)
            .map(|c| sc.spawn(move || c.iter().map(|(id, st)| (id.clone(), load_or_build(chats_dir, cache_dir, id, *st, false))).collect::<Vec<_>>()))
            .collect();
        handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    })
}

/// The merged index over one folder of chats.
pub(crate) struct Index {
    chats_dir: PathBuf,
    cache_dir: PathBuf,
    by_id: FxMap<String, u32>,
    slots: Vec<Option<Entry>>,
    postings: Vec<FxMap<String, Vec<Block>>>,
    log_cache: Mutex<LogCache>,
    #[cfg(target_os = "linux")]
    watch: Option<DirWatch>,
    units: u64,
    lens: u64,
    dead: usize,
    refresh_gen: u64,
    loaded: bool,
}

impl Index {
    pub(crate) fn new(chats_dir: PathBuf, cache_dir: PathBuf) -> Index {
        Index {
            chats_dir,
            cache_dir,
            by_id: FxMap::default(),
            slots: Vec::new(),
            postings: (0..SHARDS).map(|_| FxMap::default()).collect(),
            log_cache: Mutex::new(LogCache::default()),
            #[cfg(target_os = "linux")]
            watch: None,
            units: 0,
            lens: 0,
            dead: 0,
            refresh_gen: 0,
            loaded: false,
        }
    }

    fn chat_path(&self, id: &str) -> PathBuf { self.chats_dir.join(format!("{id}.json")) }
    fn blocks(&self, word: &str) -> Option<&Vec<Block>> { self.postings[shard_of(word) as usize].get(word) }
    fn insert(&mut self, id: &str, b: Built) { self.insert_many(vec![(id.into(), b)]); }

    fn insert_many(&mut self, list: Vec<(String, Built)>) {
        let seen_gen = self.refresh_gen;
        let mut words = Vec::with_capacity(list.len());
        for (id, b) in list {
            self.remove(&id);
            let slot = self.slots.len() as u32;
            self.units += b.units.len() as u64;
            self.lens += b.units.iter().map(|u| u.len as u64).sum::<u64>();
            self.slots.push(Some(Entry { id: id.clone(), stamp: b.stamp, meta: b.meta, units: b.units, posts: b.posts, seen_gen }));
            self.by_id.insert(id, slot);
            words.push((slot, b.words, b.terms, b.shards));
        }
        let fill = |maps: &mut [(usize, &mut FxMap<String, Vec<Block>>)]| {
            let mut mine = [usize::MAX; SHARDS];
            for (k, (shard, _)) in maps.iter().enumerate() { mine[*shard] = k; }
            for (slot, w, terms, shards) in &words {
                for (t, sh) in terms.iter().zip(shards) {
                    let k = mine[*sh as usize];
                    if k == usize::MAX { continue; }
                    let word = &w[t.at as usize..t.end as usize];
                    let block = Block { slot: *slot, start: t.start, len: t.len };
                    if let Some(v) = maps[k].1.get_mut(word) { v.push(block); } else { maps[k].1.insert(word.into(), vec![block]); }
                }
            }
        };
        let threads = worker_threads(words.len());
        let mut maps: Vec<_> = self.postings.iter_mut().enumerate().collect();
        if threads == 1 { fill(&mut maps); }
        else { std::thread::scope(|sc| { for chunk in maps.chunks_mut(SHARDS.div_ceil(threads)) { sc.spawn(|| fill(chunk)); } }); }
    }

    fn remove(&mut self, id: &str) {
        self.log_cache.get_mut().unwrap_or_else(|e| e.into_inner()).remove(id);
        let Some(slot) = self.by_id.remove(id) else { return };
        if let Some(e) = self.slots[slot as usize].take() {
            self.units -= e.units.len() as u64;
            self.lens -= e.units.iter().map(|u| u.len as u64).sum::<u64>();
            self.dead += 1;
        }
        if self.dead > 64 && self.dead * 4 > self.slots.len() { self.compact(); }
    }

    fn compact(&mut self) {
        let slots = &self.slots;
        for map in &mut self.postings {
            map.retain(|_, list| { list.retain(|b| slots[b.slot as usize].is_some()); !list.is_empty() });
        }
        self.dead = 0;
    }

    fn slot_matches(&self, id: &str, stamp: Stamp) -> bool {
        self.by_id.get(id).and_then(|s| self.slots[*s as usize].as_ref()).is_some_and(|e| e.stamp == stamp)
    }

    pub(crate) fn reindex(&mut self, id: &str) {
        self.reindex_inner(id, false);
    }

    fn reindex_inner(&mut self, id: &str, force: bool) {
        if !id_ok(id) { return; }
        match stamp_of(&self.chat_path(id)) {
            None => self.remove(id),
            Some(stamp) if force || !self.slot_matches(id, stamp) => {
                match load_or_build(&self.chats_dir, &self.cache_dir, id, stamp, force) {
                    Some(b) => self.insert(id, b),
                    None => self.remove(id),
                }
            }
            Some(_) => {}
        }
    }

    pub(crate) fn refresh(&mut self) {
        #[cfg(target_os = "linux")]
        {
            if self.loaded && let Some(w) = &self.watch {
                match w.drain() {
                    WatchDelta::Clean => return,
                    WatchDelta::Changed(ids) => {
                        for id in ids { self.reindex_inner(&id, true); }
                        return;
                    }
                    WatchDelta::FullRescan => {
                        self.watch = DirWatch::new(&self.chats_dir);
                    }
                }
            } else {
                self.watch = DirWatch::new(&self.chats_dir);
            }
        }
        self.refresh_gen = self.refresh_gen.wrapping_add(1);
        let scan_gen = self.refresh_gen;
        let prev_count = self.by_id.len();
        let mut seen_existing = 0usize;
        let mut todo: Vec<(String, Stamp)> = Vec::new();
        for ent in fs::read_dir(&self.chats_dir).into_iter().flatten().flatten() {
            let name = ent.file_name();
            let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".json")).filter(|id| id_ok(id)) else { continue };
            let Some(stamp) = stamp_of_entry(&ent) else { continue };
            if let Some(&slot) = self.by_id.get(id)
                && let Some(e) = self.slots[slot as usize].as_mut()
            {
                if e.seen_gen != scan_gen {
                    e.seen_gen = scan_gen;
                    seen_existing += 1;
                }
                if e.stamp != stamp {
                    todo.push((id.to_string(), stamp));
                }
                continue;
            }
            todo.push((id.to_string(), stamp));
        }
        if seen_existing < prev_count {
            let gone: Vec<String> = self
                .slots
                .iter()
                .filter_map(|opt| opt.as_ref().filter(|e| e.seen_gen != scan_gen).map(|e| e.id.clone()))
                .collect();
            for id in &gone { self.remove(id); }
        }
        if !todo.is_empty() {
            let mut fresh = Vec::new();
            for (id, b) in load_many(&self.chats_dir, &self.cache_dir, todo) {
                if let Some(b) = b { fresh.push((id, b)); } else { self.remove(&id); }
            }
            if !fresh.is_empty() { self.insert_many(fresh); }
        }
        if !self.loaded { self.loaded = true; self.prune_cache(); }
    }

    fn prune_cache(&self) {
        let Ok(rd) = fs::read_dir(&self.cache_dir) else { return };
        let deleted = self.chats_dir.join("deleted");
        for ent in rd.flatten() {
            let name = ent.file_name();
            let Some(name) = name.to_str() else { continue };
            match name.strip_suffix(".json") {
                None if name.contains(".tmp.") => { let _ = fs::remove_file(ent.path()); }
                Some(id) if !self.by_id.contains_key(id) && !deleted.join(name).exists() && !self.chat_path(id).exists() => { let _ = fs::remove_file(ent.path()); }
                _ => {}
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize { self.by_id.len() }

    fn chat_allowed(&self, e: &Entry, q: &Query) -> bool {
        if (e.meta.helper && !q.include_helpers) || q.exclude.iter().any(|x| x == &e.id) { return false; }
        match &q.project {
            None => true,
            Some(None) => e.meta.project.is_none(),
            Some(Some(p)) => e.meta.project.as_deref().is_some_and(|x| crate::projects::same(p, x)),
        }
    }

    fn unit_allowed(u: &UnitMeta, q: &Query) -> bool {
        u.kind.is_for(q.role) && q.since.is_none_or(|s| u.at >= s) && q.until.is_none_or(|t| u.at <= t)
    }

    #[cfg_attr(not(test), allow(dead_code))]
    fn rank(&self, q: &Query) -> (Vec<(u32, f64, u32)>, bool) {
        let terms = query_terms(&q.text);
        self.rank_with_terms(q, &terms)
    }

    fn rank_with_terms(&self, q: &Query, terms: &[String]) -> (Vec<(u32, f64, u32)>, bool) {
        if terms.is_empty() || self.units == 0 { return (Vec::new(), false); }
        #[derive(Default)]
        struct RankScratch {
            ok_chat: Vec<u8>,
            ok_touched: Vec<u32>,
            slot_off: Vec<u32>,
            masks: Vec<u64>,
            touched: Vec<u32>,
            flat_scores: Vec<f64>,
        }
        std::thread_local! {
            static SCRATCH: std::cell::RefCell<RankScratch> = std::cell::RefCell::new(RankScratch::default());
        }
        SCRATCH.with(|cell| {
            let mut guard = cell.borrow_mut();
            let sc = &mut *guard;
            if sc.ok_chat.len() < self.slots.len() {
                sc.ok_chat.resize(self.slots.len(), 0);
                sc.slot_off.resize(self.slots.len(), u32::MAX);
                sc.masks.resize(self.slots.len(), 0);
            }
            sc.flat_scores.clear();
            let n_units = self.units as f64;
            let avg = (self.lens as f64 / n_units).max(1.0);
            let filter_units = q.role != Role::Any || q.since.is_some() || q.until.is_some();
            let k1_p1 = K1 + 1.0;
            for (j, t) in terms.iter().enumerate() {
                let Some(list) = self.blocks(t) else { continue };
                let df = if self.dead == 0 {
                    list.iter().map(|b| b.len as u64).sum::<u64>() as f64
                } else {
                    list.iter().filter(|b| self.slots[b.slot as usize].is_some()).map(|b| b.len as u64).sum::<u64>() as f64
                };
                if df == 0.0 { continue; }
                let idf = (1.0 + (n_units - df + 0.5) / (df + 0.5)).ln();
                let bit = 1u64 << j;
                for b in list {
                    let sidx = b.slot as usize;
                    let Some(e) = self.slots[sidx].as_ref() else { continue };
                    let flag = sc.ok_chat[sidx];
                    if flag == 1 { continue; }
                    if flag == 0 {
                        let allowed = self.chat_allowed(e, q);
                        sc.ok_chat[sidx] = if allowed { 2 } else { 1 };
                        sc.ok_touched.push(b.slot);
                        if !allowed { continue; }
                    }
                    let ulen = e.units.len();
                    let mut base = sc.slot_off[sidx];
                    if base == u32::MAX {
                        base = sc.flat_scores.len() as u32;
                        sc.flat_scores.resize(sc.flat_scores.len() + ulen, 0.0);
                        sc.slot_off[sidx] = base;
                        sc.touched.push(b.slot);
                    }
                    let scores = &mut sc.flat_scores[base as usize..base as usize + ulen];
                    let mut matched_any = false;
                    for &p in &e.posts[b.start as usize..(b.start + b.len) as usize] {
                        let unit = (p >> 8) as usize;
                        let u = &e.units[unit];
                        if filter_units && !Self::unit_allowed(u, q) { continue; }
                        let tf = (p & 0xff) as f64;
                        let mut s = idf * tf * k1_p1 / (tf + K1 * (1.0 - B + B * u.len as f64 / avg));
                        if u.kind == Kind::Title { s *= TITLE_BOOST; }
                        scores[unit] += s;
                        matched_any = true;
                    }
                    if matched_any {
                        sc.masks[sidx] |= bit;
                    }
                }
            }
            let all = if terms.len() >= 64 { u64::MAX } else { (1u64 << terms.len()) - 1 };
            let used_or = !sc.touched.iter().any(|&slot| sc.masks[slot as usize] == all);
            let now = paths::now_secs() as u64;
            let updated = |slot: u32| self.slots[slot as usize].as_ref().map(|e| e.meta.updated).unwrap_or(0);
            let id = |slot: u32| self.slots[slot as usize].as_ref().map(|e| e.id.as_str()).unwrap_or("");
            let mut ranked: Vec<(u32, f64, u32)> = Vec::new();
            for &slot in &sc.touched {
                let sidx = slot as usize;
                if !used_or && sc.masks[sidx] != all { continue; }
                let Some(e) = self.slots[sidx].as_ref() else { continue };
                let base = sc.slot_off[sidx] as usize;
                let (mut best_s, mut best_u, mut sec_s) = (0.0f64, 0u32, 0.0f64);
                for (u, &s) in sc.flat_scores[base..base + e.units.len()].iter().enumerate() {
                    if s <= 0.0 { continue; }
                    if s > best_s {
                        sec_s = best_s;
                        best_s = s;
                        best_u = u as u32;
                    } else if s > sec_s {
                        sec_s = s;
                    }
                }
                if best_s > 0.0 {
                    let rec = if e.meta.updated == 0 {
                        1.0
                    } else {
                        1.0 + 0.15 * (-(now.saturating_sub(e.meta.updated) as f64 / 86_400.0) / 14.0).exp()
                    };
                    ranked.push((slot, (best_s + SECOND_BEST * sec_s) * rec, best_u));
                }
            }
            for slot in sc.ok_touched.drain(..) { sc.ok_chat[slot as usize] = 0; }
            for slot in sc.touched.drain(..) {
                let sidx = slot as usize;
                sc.slot_off[sidx] = u32::MAX;
                sc.masks[sidx] = 0;
            }
            ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| updated(b.0).cmp(&updated(a.0))).then_with(|| id(b.0).cmp(id(a.0))));
            (ranked, used_or)
        })
    }

    pub(crate) fn find(&self, q: &Query) -> (Vec<Hit>, bool) {
        let terms = query_terms(&q.text);
        let (ranked, used_or) = self.rank_with_terms(q, &terms);
        let limit = if q.limit == 0 { 10 } else { q.limit };
        let mut hits = Vec::with_capacity(limit.min(ranked.len()));
        let mut cache = self.log_cache.lock().unwrap_or_else(|e| e.into_inner());
        for (slot, score, unit) in ranked {
            if hits.len() >= limit { break; }
            let Some(e) = self.slots[slot as usize].as_ref() else { continue };
            let path = self.chat_path(&e.id);
            let Some(cached_log) = cache.get_or_load(&e.id, e.stamp, &path) else { continue };
            let mut u = e.units[unit as usize];
            if u.kind == Kind::Title && let Some(other) = self.best_message(slot, e, q, &terms) { u = other; }
            let (kind, snippet, marks) = if u.kind == Kind::Title {
                let (sn, mk) = snippet_of_terms(&e.meta.title, &terms);
                (Kind::Title, sn, mk)
            } else if let Some((k, flat)) = cached_log.unit_snippet(u.index as usize) {
                let (sn, mk) = snippet_of_clean_pred(flat, |t| terms.iter().any(|q| q == t));
                (k, sn, mk)
            } else {
                let (sn, mk) = snippet_of_clean_pred("", |_| false);
                (u.kind, sn, mk)
            };
            let index = if u.kind == Kind::Title { 0 } else { u.index as usize };
            let around = hits.is_empty().then(|| around_of(cached_log, index, u.kind != Kind::Title, &terms));
            hits.push(Hit { chat: e.id.clone(), title: e.meta.title.clone(), project: e.meta.project.clone(), at: u.at, index, snippet, around,
                            kind: kind.name(), archived: e.meta.archived, helper: e.meta.helper, marks, score, updated: e.meta.updated });
        }
        (hits, used_or)
    }

    fn best_message(&self, slot: u32, e: &Entry, q: &Query, terms: &[String]) -> Option<UnitMeta> {
        let mut score: FxMap<u32, u32> = FxMap::default();
        for t in terms {
            for b in self.blocks(t).into_iter().flatten().filter(|b| b.slot == slot) {
                for &p in &e.posts[b.start as usize..(b.start + b.len) as usize] {
                    let u = &e.units[(p >> 8) as usize];
                    if u.kind != Kind::Title && Self::unit_allowed(u, q) { *score.entry(p >> 8).or_default() += 1; }
                }
            }
        }
        score.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0))).map(|(u, _)| e.units[u as usize])
    }
}

fn clean_snippet_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(4096));
    let mut prev_space = true;
    for line in text.lines() {
        let mut chars = line.trim_start().trim_start_matches('#').trim_start_matches('>').trim_start().chars().peekable();
        while let Some(c) = chars.next() {
            if c == '`' { continue; }
            if matches!(c, '*' | '_') && chars.peek() == Some(&c) { chars.next(); continue; }
            if c.is_whitespace() {
                if !prev_space { out.push(' '); prev_space = true; }
            } else { out.push(c); prev_space = false; }
        }
        if !prev_space { out.push(' '); prev_space = true; }
    }
    while out.ends_with(' ') { out.pop(); }
    out
}

fn snippet_of_clean_pred(flat: &str, has_term: impl Fn(&str) -> bool) -> (String, Vec<[usize; 2]>) {
    let mut first_byte = 0usize;
    for_each_span(flat, |t, at, _| {
        if has_term(t) { first_byte = at; return ControlFlow::Break(()); }
        ControlFlow::Continue(())
    });
    let win = |total: usize, first: usize, is_sp: &dyn Fn(usize) -> bool| -> (usize, usize, bool) {
        let mut start = if total <= SNIPPET_CHARS { 0 } else { first.saturating_sub(60).min(total - SNIPPET_CHARS) };
        if start > 0 && start < first
            && let Some(off) = (start..first.min(start + 18)).position(|i| is_sp(i))
            && start + off + 1 <= first
        { start += off + 1; }
        let avail = SNIPPET_CHARS - usize::from(start > 0);
        let mut end = (start + avail).min(total);
        let cut_end = end < total;
        if cut_end {
            end = (start + avail.saturating_sub(1)).min(total);
            let floor = end.saturating_sub(18).max(first + 1);
            if floor < end && let Some(off) = (floor..end).rposition(|i| is_sp(i)) { end = floor + off; }
        }
        (start, end, cut_end)
    };
    let mut s = String::with_capacity(SNIPPET_CHARS + 6);
    if flat.is_ascii() {
        let b = flat.as_bytes();
        let (start, end, cut_end) = win(b.len(), first_byte, &|i| b[i] == b' ');
        if start > 0 { s.push('…'); }
        s.push_str(&flat[start..end]);
        if cut_end { s.push('…'); }
    } else {
        let chars: Vec<char> = flat.chars().collect();
        let first = flat[..first_byte].chars().count();
        let (start, end, cut_end) = win(chars.len(), first, &|i| chars[i] == ' ');
        if start > 0 { s.push('…'); }
        s.extend(&chars[start..end]);
        if cut_end { s.push('…'); }
    }
    let marks = marks_in_pred(&s, &has_term);
    (s, marks)
}

fn snippet_of_pred(text: &str, has_term: impl Fn(&str) -> bool) -> (String, Vec<[usize; 2]>) {
    snippet_of_clean_pred(&clean_snippet_text(text), has_term)
}

fn snippet_of_terms(text: &str, terms: &[String]) -> (String, Vec<[usize; 2]>) {
    snippet_of_pred(text, |t| terms.iter().any(|q| q == t))
}

#[cfg(test)]
fn snippet_of(text: &str, terms: &HashSet<String>) -> (String, Vec<[usize; 2]>) {
    snippet_of_pred(text, |t| terms.contains(t))
}

fn marks_in_pred(s: &str, has_term: impl Fn(&str) -> bool) -> Vec<[usize; 2]> {
    let (mut out, is_ascii) = (Vec::<[usize; 2]>::new(), s.is_ascii());
    let (mut last_byte, mut last_u16) = (0usize, 0usize);
    let mut to_u16 = |byte: usize| -> usize {
        if is_ascii { return byte; }
        if byte >= last_byte { last_u16 += s[last_byte..byte].encode_utf16().count(); last_byte = byte; last_u16 }
        else { s[..byte].encode_utf16().count() }
    };
    for_each_span(s, |t, a, b| {
        if has_term(t) {
            let (ua, ub) = (to_u16(a), to_u16(b));
            match out.last_mut() {
                Some(last) if ua <= last[1] => last[1] = last[1].max(ub),
                _ => out.push([ua, ub]),
            }
        }
        ControlFlow::Continue(())
    });
    out
}

/// Matched word ranges in `s`, as `[start, end)` UTF-16 code units, merging adjacent/overlapping spans.
pub fn marks_in(s: &str, terms: &HashSet<String>) -> Vec<[usize; 2]> {
    marks_in_pred(s, |t| terms.contains(t))
}

fn around_of(cached: &mut CachedLog, index: usize, matched: bool, terms: &[String]) -> Vec<Value> {
    let item = |i: usize, kind: Kind, text: &str, me: bool| {
        let (shown, truncated) = match text.char_indices().nth(AROUND_CHARS) {
            Some((cut, _)) => (&text[..cut], true),
            None => (text, false),
        };
        let mut v = json!({"index": i, "kind": kind.name(), "role": if kind == Kind::User { "user" } else { "ai" },
                           "text": shown, "truncated": truncated});
        if me {
            v["match"] = json!(true);
            v["marks"] = json!(marks_in_pred(shown, |t| terms.iter().any(|q| q == t)));
        }
        v
    };
    let total = cached.log.len();
    let mut before: Vec<(usize, Kind, String)> = Vec::with_capacity(AROUND);
    for i in (0..index.min(total)).rev() {
        if let Some((k, t)) = cached.unit_at(i)
            && matches!(k, Kind::User | Kind::Text)
            && !t.trim().is_empty()
        {
            before.push((i, *k, t.clone()));
            if before.len() >= AROUND { break; }
        }
    }
    let mut after: Vec<(usize, Kind, String)> = Vec::with_capacity(AROUND);
    for i in (index + 1)..total {
        if let Some((k, t)) = cached.unit_at(i)
            && matches!(k, Kind::User | Kind::Text)
            && !t.trim().is_empty()
        {
            after.push((i, *k, t.clone()));
            if after.len() >= AROUND { break; }
        }
    }
    let mut out: Vec<Value> = Vec::with_capacity(before.len() + after.len() + usize::from(matched));
    for (i, k, t) in before.into_iter().rev() {
        out.push(item(i, k, &t, false));
    }
    if matched && let Some((k, t)) = cached.unit_at(index) {
        let (k, t) = (*k, t.as_str());
        out.push(item(index, k, t, true));
    }
    for (i, k, t) in after {
        out.push(item(i, k, &t, false));
    }
    out
}

// --------------------------------------------------------------------------------------------- the app's index

static INDEX: LazyLock<Mutex<Index>> = LazyLock::new(|| Mutex::new(Index::new(paths::work("chats"), paths::work("chat-index"))));
static PENDING: LazyLock<(Mutex<HashMap<String, Instant>>, Condvar)> =
    LazyLock::new(|| (Mutex::new(HashMap::new()), Condvar::new()));
static WORKER: Once = Once::new();

fn index() -> MutexGuard<'static, Index> { INDEX.lock().unwrap_or_else(|e| e.into_inner()) }
fn pending() -> MutexGuard<'static, HashMap<String, Instant>> { PENDING.0.lock().unwrap_or_else(|e| e.into_inner()) }

fn start_worker() {
    WORKER.call_once(|| {
        let _ = std::thread::Builder::new().name("chat-index".into()).spawn(|| loop {
            let due: Vec<String> = {
                let mut p = pending();
                loop {
                    if p.is_empty() {
                        p = PENDING.1.wait(p).unwrap_or_else(|e| e.into_inner());
                        continue;
                    }
                    let now = Instant::now();
                    let next_at = p.values().copied().min().expect("non-empty pending map");
                    if next_at <= now {
                        let due: Vec<String> = p.iter().filter(|(_, at)| **at <= now).map(|(id, _)| id.clone()).collect();
                        for id in &due { p.remove(id); }
                        break due;
                    }
                    let wait = next_at.saturating_duration_since(now);
                    let (next_p, _) = PENDING.1.wait_timeout(p, wait).unwrap_or_else(|e| e.into_inner());
                    p = next_p;
                }
            };
            if due.is_empty() { continue; }
            let mut ix = index();
            if ix.loaded { due.iter().for_each(|id| ix.reindex(id)); }
        });
    });
}

/// Search every saved chat (refreshing the index first).
pub fn search(q: &Query) -> (Vec<Hit>, bool) { let mut ix = index(); ix.refresh(); ix.find(q) }

/// Schedule a saved chat for reindexing after the debounce window.
pub fn note_saved(id: &str) {
    if !id_ok(id) { return; }
    {
        let mut p = pending();
        p.entry(id.into()).or_insert_with(|| Instant::now() + DEBOUNCE);
        PENDING.1.notify_one();
    }
    start_worker();
}

/// Remove a deleted or moved chat from the search index immediately.
pub fn note_deleted(id: &str) {
    { pending().remove(id); }
    index().remove(id);
}

/// Reindex a restored chat immediately if the index is loaded.
pub fn note_restored(id: &str) { let mut ix = index(); if ix.loaded { ix.reindex(id); } }

/// Preload the chat index on a background thread at launch.
pub fn warm() {
    let _ = std::thread::Builder::new().name("chat-index-warm".into()).spawn(|| {
        index().refresh();
        paths::return_freed_memory();
        start_worker();
    });
}

/// Serialize a `Hit` for MCP tools and API responses.
pub fn hit_json(h: &Hit) -> Value {
    let role = match h.kind { "user" => "user", "title" => "title", _ => "ai" };
    let mut v = json!({"chatId": h.chat, "title": h.title, "project": h.project, "at": h.at, "updated": h.updated,
                       "index": h.index, "kind": h.kind, "role": role, "snippet": h.snippet, "marks": h.marks,
                       "archived": h.archived, "score": (h.score * 1000.0).round() / 1000.0});
    if h.helper { v["helper"] = json!(true); }
    if let Some(a) = &h.around { v["around"] = json!(a); }
    v
}

/// 10x today's data: 1,000 made-up chats, about 140 MB: a full rebuild, a cold load from the cache, and 200 queries.
/// `cargo test --quiet chat_index::bench_ten_x -- --ignored --nocapture`.
#[cfg(test)]
#[test]
#[ignore]
fn bench_ten_x() {
    tests::ten_x();
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn temp(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("fridae-chat-index-{name}-{}-{}", std::process::id(), paths::random_hex(3)));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("chats")).unwrap();
        Dir(d)
    }
    fn ix(d: &Dir) -> Index {
        Index::new(d.0.join("chats"), d.0.join("chat-index"))
    }
    fn write(d: &Path, id: &str, title: &str, updated: u64, events: Vec<Value>) {
        let v = json!({"id": id, "name": title, "project": null, "parent": null, "role": null, "team": null, "updated": updated, "events": events});
        fs::write(d.join("chats").join(format!("{id}.json")), v.to_string()).unwrap();
    }
    fn user(t: &str) -> Value {
        json!({"kind": "user", "text": t})
    }
    fn ai(t: &str) -> Value {
        json!({"kind": "text", "text": t})
    }
    fn found(i: &mut Index, q: &Query) -> (Vec<String>, bool) {
        i.refresh();
        let (h, or) = i.find(q);
        (h.into_iter().map(|h| h.chat).collect(), or)
    }

    #[test]
    fn tokens_fold_plurals_drop_single_letters_and_pair_cjk() {
        assert_eq!(tokens("The Menu palettes, a 7 x CAFÉ"), ["the", "menu", "palette", "7", "café"]);
        assert_eq!(tokens("東京タワー"), ["東京", "京タ", "タワ", "ワー"]);
        assert_eq!(tokens("is gas glass"), ["is", "gas", "glas"]);
        // CamelCase / acronym splitting and hex-SHA noise suppression
        assert_eq!(tokens("fooBar HTTPServer parseURL"), ["foo", "bar", "http", "server", "parse", "url"]);
        assert_eq!(tokens("commit a1b2c3d 0123456789abcdef0123456789abcdef01234567 defaced"), ["commit", "defaced"]);
    }

    #[test]
    fn recency_boosts_fresh_chats_and_snippets_strip_markdown() {
        let d = temp("recency");
        let now = paths::now_secs() as u64;
        write(&d.0, "c1000000000001-1", "Old", now.saturating_sub(60 * 86_400), vec![user("phoenix engine tuning")]);
        write(&d.0, "c1000000000002-1", "New", now, vec![user("phoenix engine tuning")]);
        let mut i = ix(&d);
        i.refresh();
        let (h, _) = i.find(&Query::new("phoenix"));
        assert_eq!(h[0].chat, "c1000000000002-1");
        assert!(h[0].score > h[1].score, "fresh chat outranks 60-day-old identical match");
        let terms: HashSet<String> = ["http", "server"].into_iter().map(str::to_string).collect();
        let (snip, marks) = snippet_of("## **Heading** check `HTTPServer` config now", &terms);
        assert!(!snip.contains("**") && !snip.contains('`') && !snip.starts_with('#'), "{snip}");
        assert!(!marks.is_empty());
    }

    #[test]
    fn ranks_by_bm25_and_groups_by_chat() {
        let d = temp("rank");
        // c-many: the words in two messages (best + 0.3 second); c-one: once, in a long message; c-none: no match
        write(&d.0, "c1000000000001-1", "First", 100, vec![user("menu palette menu palette please"), ai("the menu palette is done"), user("thanks")]);
        write(&d.0, "c1000000000002-1", "Second", 200, vec![user(&format!("menu palette {}", "filler words here ".repeat(30)))]);
        write(&d.0, "c1000000000003-1", "Third", 300, vec![user("nothing about it")]);
        let mut i = ix(&d);
        let (ids, or) = found(&mut i, &Query::new("menu palette"));
        assert!(!or);
        assert_eq!(ids, ["c1000000000001-1", "c1000000000002-1"]);
        // grouped: one hit per chat, with the best message's place
        let (h, _) = i.find(&Query::new("menu palette"));
        assert_eq!(h[0].index, 0);
        assert!(h[0].score > h[1].score);
        // ties go to the newer chat
        write(&d.0, "c1000000000004-1", "Fourth", 400, vec![user("tie word")]);
        write(&d.0, "c1000000000005-1", "Fifth", 500, vec![user("tie word")]);
        assert_eq!(found(&mut i, &Query::new("tie")).0, ["c1000000000005-1", "c1000000000004-1"]);
    }

    #[test]
    fn title_match_gets_double_weight() {
        let d = temp("title");
        write(&d.0, "c1000000000001-1", "Shader notes", 100, vec![user("about lighting")]);
        write(&d.0, "c1000000000002-1", "Lighting", 200, vec![user("shader notes")]);
        let mut i = ix(&d);
        i.refresh();
        let (h, _) = i.find(&Query::new("shader"));
        assert_eq!(h[0].chat, "c1000000000001-1", "the title outranks the same words in a message");
        // the same words in the title score twice what they score in a message of the same length
        let q = Query::new("shader");
        let (r, _) = i.rank(&q);
        let s1 = r.iter().find(|x| i.slots[x.0 as usize].as_ref().unwrap().id == "c1000000000001-1").unwrap().1;
        let s2 = r.iter().find(|x| i.slots[x.0 as usize].as_ref().unwrap().id == "c1000000000002-1").unwrap().1;
        assert!((s1 / s2 - 2.0).abs() < 1e-9, "{s1} {s2}");
        // a title match shows a message of the chat, and says so
        assert_eq!(h[0].kind, "title");
    }

    #[test]
    fn falls_back_to_or_and_says_so() {
        let d = temp("or");
        write(&d.0, "c1000000000001-1", "A", 100, vec![user("apples here")]);
        write(&d.0, "c1000000000002-1", "B", 200, vec![user("oranges there")]);
        let mut i = ix(&d);
        let (ids, or) = found(&mut i, &Query::new("apples oranges"));
        assert!(or);
        assert_eq!(ids.len(), 2);
        write(&d.0, "c1000000000003-1", "C", 50, vec![user("apples"), ai("and oranges")]);
        let (ids, or) = found(&mut i, &Query::new("apples oranges"));
        assert!(!or, "one chat has every word, in two messages");
        assert_eq!(ids, ["c1000000000003-1"]);
    }

    #[test]
    fn cjk_is_found_by_bigrams() {
        let d = temp("cjk");
        write(&d.0, "c1000000000001-1", "旅", 100, vec![user("明日は東京タワーに行きます")]);
        write(&d.0, "c1000000000002-1", "其他", 200, vec![user("我们在北京见面")]);
        let mut i = ix(&d);
        assert_eq!(found(&mut i, &Query::new("東京")).0, ["c1000000000001-1"]);
        assert_eq!(found(&mut i, &Query::new("北京")).0, ["c1000000000002-1"]);
        let (h, _) = i.find(&Query::new("東京"));
        let s: Vec<u16> = h[0].snippet.encode_utf16().collect();
        let [a, b] = h[0].marks[0];
        assert_eq!(String::from_utf16(&s[a..b]).unwrap(), "東京");
    }

    #[test]
    fn role_user_skips_ai_text() {
        let d = temp("role");
        write(&d.0, "c1000000000001-1", "A", 100, vec![user("hello"), ai("the walrus said")]);
        write(&d.0, "c1000000000002-1", "B", 200, vec![user("my walrus")]);
        let mut i = ix(&d);
        let mut q = Query::new("walrus");
        q.role = Role::User;
        assert_eq!(found(&mut i, &q).0, ["c1000000000002-1"]);
        q.role = Role::Ai;
        assert_eq!(found(&mut i, &q).0, ["c1000000000001-1"]);
        q.role = Role::Any;
        assert_eq!(found(&mut i, &q).0.len(), 2);
    }

    #[test]
    fn top_hit_has_three_messages_each_side() {
        let d = temp("around");
        let mut ev: Vec<Value> = (0..10).map(|n| if n % 2 == 0 { user(&format!("message {n}")) } else { ai(&format!("reply {n}")) }).collect();
        ev.insert(5, json!({"kind": "tool", "label": "Ran a command", "t": 1.0}));
        ev[6] = user("the needle is here");
        write(&d.0, "c1000000000001-1", "A", 100, ev);
        write(&d.0, "c1000000000002-1", "B", 50, vec![user(&format!("needle {}", "and many other words ".repeat(20))), ai("x")]);
        let mut i = ix(&d);
        i.refresh();
        let (h, _) = i.find(&Query::new("needle"));
        assert_eq!(h.len(), 2);
        let top = &h[0];
        let around = top.around.as_ref().expect("the top hit brings its neighbours");
        assert!(h[1].around.is_none(), "only the top hit");
        let idx: Vec<u64> = around.iter().map(|v| v["index"].as_u64().unwrap()).collect();
        // positions 2,3,4 (5 is a tool step, not a message), the match at 6, then 7,8,9
        assert_eq!(idx, [2, 3, 4, 6, 7, 8, 9]);
        assert_eq!(around[3]["match"], true);
        assert_eq!(top.index, 6);
        assert!(h[1].snippet.chars().count() <= SNIPPET_CHARS);
    }

    #[test]
    fn a_deleted_chat_disappears_and_a_restored_one_returns() {
        // through the app's own delete and restore (agents.rs), on the app's own index
        let _ = index().len();
        let id = format!("c17000000{:05}-9", std::process::id() % 100_000);
        let word = format!("quokka{}", paths::random_hex(3));
        let file = paths::work("chats").join(format!("{id}.json"));
        fs::create_dir_all(paths::work("chats")).unwrap();
        fs::write(&file, json!({"id": id, "name": "Deleted test", "updated": 1, "events": [user(&format!("find the {word}"))]}).to_string()).unwrap();
        let ids = |q: &str| search(&Query::new(q)).0.into_iter().map(|h| h.chat).collect::<Vec<_>>();
        assert_eq!(ids(&word), [id.clone()]);
        assert!(crate::agents::delete_chat(&id));
        assert!(ids(&word).is_empty(), "never shown after it was deleted");
        // even before any look at the folder (note_deleted took it out)
        assert!(index().find(&Query::new(&word)).0.is_empty());
        assert!(crate::agents::restore_chat(&id));
        assert_eq!(index().find(&Query::new(&word)).0.len(), 1, "back at once (note_restored)");
        assert_eq!(ids(&word), [id.clone()]);
        let _ = fs::remove_file(&file);
        let _ = fs::remove_file(paths::work("chat-index").join(format!("{id}.json")));
        assert!(ids(&word).is_empty());
    }

    #[test]
    fn a_changed_file_is_reindexed_by_mtime_and_len() {
        let d = temp("changed");
        write(&d.0, "c1000000000001-1", "A", 100, vec![user("first words")]);
        let mut i = ix(&d);
        assert_eq!(found(&mut i, &Query::new("first")).0.len(), 1);
        let cache = d.0.join("chat-index").join("c1000000000001-1.json");
        assert!(cache.exists(), "its words are kept beside it");
        write(&d.0, "c1000000000001-1", "A", 100, vec![user("first words"), ai("now a second message")]);
        assert_eq!(found(&mut i, &Query::new("second")).0.len(), 1, "the change in length is seen");
        // a fresh index reads the cache, made for this very file
        let mut cold = ix(&d);
        assert_eq!(found(&mut cold, &Query::new("second")).0.len(), 1);
        // a cache for another version of the file is not used
        let mut v: Value = serde_json::from_slice(&fs::read(&cache).unwrap()).unwrap();
        v["terms"] = json!({"bogus": [1, 1]});
        v["len"] = json!(1);
        fs::write(&cache, v.to_string()).unwrap();
        let mut again = ix(&d);
        assert_eq!(found(&mut again, &Query::new("second")).0.len(), 1);
        assert!(found(&mut again, &Query::new("bogus")).0.is_empty());
        // gone from the folder: gone from the index
        fs::remove_file(d.0.join("chats").join("c1000000000001-1.json")).unwrap();
        assert!(found(&mut i, &Query::new("first")).0.is_empty());
    }

    #[test]
    fn helpers_are_left_out_unless_asked_and_archived_are_marked() {
        let d = temp("helpers");
        let v = json!({"id": "c1000000000001-1", "name": "H", "parent": "c1", "updated": 1, "events": [user("ocelot")]});
        fs::write(d.0.join("chats").join("c1000000000001-1.json"), v.to_string()).unwrap();
        let v = json!({"id": "c1000000000002-1", "name": "A", "archived": true, "updated": 1, "events": [user("ocelot")]});
        fs::write(d.0.join("chats").join("c1000000000002-1.json"), v.to_string()).unwrap();
        fs::create_dir_all(d.0.join("chats").join("deleted")).unwrap();
        let v = json!({"id": "c1000000000003-1", "name": "D", "updated": 1, "events": [user("ocelot")]});
        fs::write(d.0.join("chats").join("deleted").join("c1000000000003-1.json"), v.to_string()).unwrap();
        let mut i = ix(&d);
        i.refresh();
        let (h, _) = i.find(&Query::new("ocelot"));
        assert_eq!(h.len(), 1);
        assert!(h[0].archived);
        let mut q = Query::new("ocelot");
        q.include_helpers = true;
        assert_eq!(i.find(&q).0.len(), 2);
        q.exclude = vec!["c1000000000001-1".into()];
        assert_eq!(i.find(&q).0.len(), 1);
    }

    /// The body of `bench_ten_x` (below the tests, so its name is `chat_index::bench_ten_x`).
    pub(super) fn ten_x() {
        let d = temp("bench");
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        // a vocabulary of 30,000 words, drawn about as words are (a few common, many rare)
        let vocab: Vec<String> = (0..30_000).map(|n| format!("w{n:x}{}", ["ab", "cd", "ef", "gh", "ij"][n % 5])).collect();
        let word = |rnd: &mut dyn FnMut() -> u64| -> usize {
            let r = (rnd() % 1_000_000) as f64 / 1_000_000.0;
            ((r * r * r) * vocab.len() as f64) as usize
        };
        let started = Instant::now();
        let mut total = 0u64;
        let n_chats: u64 = std::env::var("BENCH_N").ok().and_then(|n| n.parse().ok()).unwrap_or(1_000);
        for c in 0..n_chats {
            let mut events = Vec::new();
            let mut size = 0usize;
            let mut t = 1_700_000_000.0 + c as f64 * 1000.0;
            // shaped as real chats are: mostly tool steps, the AI's words, pictures, a few long tool outputs and
            // the user's messages, usage and turn ends (counted from today's chats)
            while size < 140_000 {
                let say = |lo: u64, hi: u64, rnd: &mut dyn FnMut() -> u64| -> String {
                    let n = lo + rnd() % (hi - lo);
                    (0..n).map(|_| vocab[word(rnd)].as_str()).collect::<Vec<_>>().join(" ")
                };
                t += 5.0;
                let r = rnd() % 1000;
                let ev = if r < 690 {
                    json!({"kind": "tool", "label": say(2, 6, &mut rnd), "detail": say(0, 14, &mut rnd), "t": t})
                } else if r < 790 {
                    json!({"kind": "text", "text": say(20, 220, &mut rnd)})
                } else if r < 865 {
                    json!({"kind": "images", "urls": (0..3).map(|k| format!("/api/media/shot-{c}-{k}-{}.png", rnd() % 100_000)).collect::<Vec<_>>()})
                } else if r < 880 {
                    json!({"kind": "tool_out", "call": format!("{:x}", rnd()), "tail": say(60, 500, &mut rnd)})
                } else if r < 895 {
                    json!({"kind": "user", "text": say(5, 90, &mut rnd), "from": "you"})
                } else if r < 920 {
                    json!({"kind": "usage", "input": rnd() % 9999, "output": rnd() % 999, "cache_read": rnd() % 99999, "cost": 0.01})
                } else {
                    json!({"kind": "done"})
                };
                size += ev.to_string().len() + 1;
                events.push(ev);
            }
            let id = format!("c{}-1", 1_700_000_000_000u64 + c);
            let v = json!({"id": id, "name": format!("Chat {c} {}", vocab[word(&mut rnd)]), "updated": 1_700_000_000 + c, "events": events});
            let s = v.to_string();
            total += s.len() as u64;
            fs::write(d.0.join("chats").join(format!("{id}.json")), s).unwrap();
        }
        println!("made {n_chats} chats, {:.0} MB, in {:.1?}", total as f64 / 1e6, started.elapsed());

        let t0 = Instant::now();
        let mut i = ix(&d);
        i.refresh();
        let rebuild = t0.elapsed();
        assert_eq!(i.len() as u64, n_chats);
        let t0 = Instant::now();
        let mut cold = ix(&d);
        cold.refresh();
        let cold_load = t0.elapsed();
        assert_eq!(cold.len() as u64, n_chats);

        let mut times = Vec::new();
        let mut found_any = 0;
        for n in 0..200 {
            let words = 1 + n % 3;
            let q: Vec<&str> = (0..words).map(|_| vocab[(rnd() % 3_000) as usize].as_str()).collect();
            let t0 = Instant::now();
            cold.refresh();
            let (h, _) = cold.find(&Query::new(&q.join(" ")));
            times.push(t0.elapsed());
            found_any += usize::from(!h.is_empty());
        }
        times.sort();
        let p50 = times[times.len() / 2];
        let p95 = times[times.len() * 95 / 100];
        println!("indexed {} documents, {} words", cold.units, cold.lens);
        println!("full rebuild {rebuild:.2?} | cold load from cache {cold_load:.2?} | query p50 {p50:.2?} p95 {p95:.2?} max {:.2?} | {found_any}/200 found",
                 times.last().unwrap());
        if n_chats == 1_000 {
            assert!(total > 130_000_000, "about 140 MB");
        }
        assert!(rebuild < Duration::from_secs(20), "full rebuild {rebuild:?}");
        assert!(cold_load < Duration::from_secs(2), "cold load {cold_load:?}");
        assert!(p95 < Duration::from_millis(50), "p95 {p95:?}");
    }
}

