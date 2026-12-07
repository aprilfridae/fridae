//! Past-chat search: one ranked index over every saved chat (docs/superpowers/specs/2026-12-02-learning-loop-design.md
//! §6). A document is one message: the user's words, the AI's words, a tool step (its label and detail), or the first
//! 2,000 characters of what a tool printed at the end. Each keeps its chat, its place in the chat (the position
//! `chat_read` gives it), its kind and its time. The chat's title is one more document, counted twice.
//!
//! Words: lower case, split where Unicode says a word ends, words of one letter dropped (digits kept), Chinese,
//! Japanese and Korean as pairs of characters, no stemming, a plural "s" folded as `rbxvault` folds it.
//!
//! Each chat's words are kept beside it in `work/chat-index/<id>.json`, made again when the chat's file changed (its
//! modified time and length), read the first time anything is searched (or at launch, `warm`, on its own thread), and
//! then kept in memory as one merged postings map. A saved chat is looked at again 5 s after its first save
//! (`note_saved`), and every search first looks over the folder (a stat of each file), so a chat that changed, left or
//! came back is never answered from what it used to be. `chats/deleted/` is never read: a deleted chat leaves at once
//! (`note_deleted`), a restored one comes back (`note_restored`). Archived chats are found, and say so; helper, expert
//! and critic chats are indexed but only found when asked for.
//!
//! Ranking is BM25 (k1 1.2, b 0.75) over the documents, keeping the chats that have every word (else, once, those
//! with any: the caller says "No chat had every word; these have some."). A chat scores its best document plus 0.3 of
//! its second best; the title counts double; ties go to the newer chat.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::hash::{BuildHasherDefault, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard, Once};
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::paths;

const K1: f64 = 1.2;
const B: f64 = 0.75;
const TITLE_BOOST: f64 = 2.0;
const SECOND_BEST: f64 = 0.3;
/// A saved chat is indexed again this long after its first save since the last indexing.
const DEBOUNCE: Duration = Duration::from_secs(5);
/// How much of a tool's printed tail is a document.
const TOOL_OUT_CHARS: usize = 2_000;
/// The longest snippet.
pub const SNIPPET_CHARS: usize = 200;
/// The messages the top hit brings on each side.
const AROUND: usize = 3;
/// The longest message text the top hit brings.
const AROUND_CHARS: usize = 1_500;
/// The most words a query is searched for.
const MAX_TERMS: usize = 32;
/// The cache's own format: another number makes every chat's words again.
const CACHE_VERSION: u64 = 4;
/// The title's document has no place in the chat.
const TITLE_INDEX: u32 = u32::MAX;

/// A quick hash for the index's words (FxHash's mixing): SipHash's protection is not needed for one's own chats, and
/// the cold load hashes millions of words.
#[derive(Default, Clone, Copy)]
struct Fx(u64);

impl Hasher for Fx {
    fn write(&mut self, bytes: &[u8]) {
        const K: u64 = 0x517c_c1b7_2722_0a95;
        let mut chunks = bytes.chunks_exact(8);
        for c in &mut chunks {
            self.0 = (self.0.rotate_left(5) ^ u64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]])).wrapping_mul(K);
        }
        for &b in chunks.remainder() {
            self.0 = (self.0.rotate_left(5) ^ b as u64).wrapping_mul(K);
        }
    }
    fn write_u8(&mut self, b: u8) {
        self.0 = (self.0.rotate_left(5) ^ b as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    fn finish(&self) -> u64 {
        // (murmur3's last mix: the table uses the low and the high bits)
        let mut h = self.0;
        h ^= h >> 33;
        h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^= h >> 33;
        h = h.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
        h ^ (h >> 33)
    }
}

type FxMap<K, V> = HashMap<K, V, BuildHasherDefault<Fx>>;

/// Whose words are searched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    User,
    Ai,
    Any,
}

/// One search.
#[derive(Clone, Debug)]
pub struct Query {
    pub text: String,
    /// One project (`Some(None)`: the chats with none), or every chat (`None`).
    pub project: Option<Option<String>>,
    pub role: Role,
    /// Seconds since 1970: only messages from then on.
    pub since: Option<u64>,
    /// Seconds since 1970: only messages until then.
    pub until: Option<u64>,
    /// Helper, expert and critic chats too.
    pub include_helpers: bool,
    /// Chat ids left out (the caller's own, those already read).
    pub exclude: Vec<String>,
    /// The most chats answered (0: 10).
    pub limit: usize,
}

impl Query {
    pub fn new(text: &str) -> Query {
        Query { text: text.to_string(), project: None, role: Role::Any, since: None, until: None, include_helpers: false, exclude: Vec::new(), limit: 10 }
    }
}

/// One chat found.
#[derive(Clone, Debug)]
pub struct Hit {
    pub chat: String,
    pub title: String,
    pub project: Option<String>,
    /// The matched message's time (seconds since 1970).
    pub at: u64,
    /// The matched message's place in the chat (`chat_read`'s position).
    pub index: usize,
    /// Up to 200 characters of the matched message, on one line, around its first matched word.
    pub snippet: String,
    /// The top hit only: the matched message with 3 messages before and 3 after.
    pub around: Option<Vec<Value>>,
    /// "user", "text", "tool", "tool_out" or "title" (the title alone matched).
    pub kind: &'static str,
    pub archived: bool,
    pub helper: bool,
    /// The matched words in `snippet`, as [start, end) in UTF-16 code units (what a page's string counts).
    pub marks: Vec<[usize; 2]>,
    pub score: f64,
    /// When the chat was last saved (seconds since 1970).
    pub updated: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Title,
    User,
    Text,
    Tool,
    ToolOut,
}

impl Kind {
    fn code(self) -> u64 {
        self as u64
    }
    fn of(code: u64) -> Option<Kind> {
        [Kind::Title, Kind::User, Kind::Text, Kind::Tool, Kind::ToolOut].get(code as usize).copied()
    }
    fn name(self) -> &'static str {
        match self {
            Kind::Title => "title",
            Kind::User => "user",
            Kind::Text => "text",
            Kind::Tool => "tool",
            Kind::ToolOut => "tool_out",
        }
    }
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
        0x3040..=0x30FF | 0x31F0..=0x31FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0xAC00..=0xD7AF | 0x1100..=0x11FF | 0x20000..=0x2FFFF)
}

/// Pure hex commit SHA / UUID segment noise: 7+ ASCII hex chars containing both digits and a-f (or 12+ pure hex).
fn is_hex_noise(word: &str) -> bool {
    let len = word.len();
    if len < 7 || !word.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    if len >= 12 {
        return true;
    }
    let has_digit = word.bytes().any(|b| b.is_ascii_digit());
    let has_hex_alpha = word.bytes().any(|b| matches!(b, b'a'..=b'f'));
    has_digit && has_hex_alpha
}

/// A word's token: lower case already; one letter dropped (a digit kept), hex SHAs dropped, and a plural "s" folded
/// (`rbxvault.stem`'s rule for "s": words of more than 4 letters).
fn finish_word(word: &str) -> Option<String> {
    let n = word.chars().count();
    if n == 0 || (n == 1 && !word.chars().all(char::is_numeric)) || is_hex_noise(word) {
        return None;
    }
    if n > 4 && word.ends_with('s') {
        return Some(word[..word.len() - 1].to_string());
    }
    Some(word.to_string())
}

/// The tokens in `s`, each with the byte range it came from. Splits CamelCase / acronym boundaries (`fooBar` ->
/// `foo`, `bar`; `HTTPServer` -> `http`, `server`) while preserving exact byte offsets for match highlighting.
fn spans(s: &str) -> Vec<(String, usize, usize)> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut word_at = 0;
    let mut prev_ascii: Option<u8> = None;
    let mut cjk: Vec<(usize, char)> = Vec::new();
    fn flush_word(out: &mut Vec<(String, usize, usize)>, word: &mut String, at: usize, end: usize) {
        if let Some(t) = finish_word(word) {
            out.push((t, at, end));
        }
        word.clear();
    }
    fn flush_cjk(out: &mut Vec<(String, usize, usize)>, run: &mut Vec<(usize, char)>) {
        if run.len() == 1 {
            let (at, c) = run[0];
            out.push((c.to_string(), at, at + c.len_utf8()));
        }
        for w in run.windows(2) {
            out.push(([w[0].1, w[1].1].iter().collect(), w[0].0, w[1].0 + w[1].1.len_utf8()));
        }
        run.clear();
    }
    let bytes = s.as_bytes();
    for (i, c) in s.char_indices() {
        if c.is_ascii() {
            if c.is_ascii_alphanumeric() {
                if !cjk.is_empty() {
                    flush_cjk(&mut out, &mut cjk);
                }
                let b = c as u8;
                let next_lower = bytes.get(i + 1).is_some_and(u8::is_ascii_lowercase);
                let camel_split = !word.is_empty()
                    && b.is_ascii_uppercase()
                    && match prev_ascii {
                        Some(p) if p.is_ascii_lowercase() => true,
                        Some(p) if p.is_ascii_uppercase() && next_lower => true,
                        _ => false,
                    };
                if camel_split {
                    flush_word(&mut out, &mut word, word_at, i);
                }
                if word.is_empty() {
                    word_at = i;
                }
                word.push(c.to_ascii_lowercase());
                prev_ascii = Some(b);
            } else {
                if !word.is_empty() {
                    flush_word(&mut out, &mut word, word_at, i);
                }
                if !cjk.is_empty() {
                    flush_cjk(&mut out, &mut cjk);
                }
                prev_ascii = None;
            }
        } else if is_cjk(c) {
            if !word.is_empty() {
                flush_word(&mut out, &mut word, word_at, i);
            }
            cjk.push((i, c));
            prev_ascii = None;
        } else if c.is_alphanumeric() {
            if !cjk.is_empty() {
                flush_cjk(&mut out, &mut cjk);
            }
            if word.is_empty() {
                word_at = i;
            }
            word.extend(c.to_lowercase());
            prev_ascii = None;
        } else {
            if !word.is_empty() {
                flush_word(&mut out, &mut word, word_at, i);
            }
            if !cjk.is_empty() {
                flush_cjk(&mut out, &mut cjk);
            }
            prev_ascii = None;
        }
    }
    if !word.is_empty() {
        flush_word(&mut out, &mut word, word_at, s.len());
    }
    if !cjk.is_empty() {
        flush_cjk(&mut out, &mut cjk);
    }
    out
}

/// The words of `s` as the index keeps them.
pub fn tokens(s: &str) -> Vec<String> {
    spans(s).into_iter().map(|(t, _, _)| t).collect()
}

/// A query's words, each once, at most 32.
fn query_terms(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    tokens(text).into_iter().filter(|t| seen.insert(t.clone())).take(MAX_TERMS).collect()
}

// ------------------------------------------------------------------------------------------------- one chat

/// A log event's searchable words, if it is a document.
fn unit_text(e: &Value) -> Option<(Kind, String)> {
    match e["kind"].as_str()? {
        "user" => Some((Kind::User, e["text"].as_str()?.to_string())),
        "text" => Some((Kind::Text, e["text"].as_str()?.to_string())),
        "tool" => {
            let label = e["label"].as_str().unwrap_or("");
            let detail = match &e["detail"] {
                Value::String(s) => s.clone(),
                Value::Null => String::new(),
                other => other.to_string(),
            };
            let t = format!("{label} {detail}");
            (!t.trim().is_empty()).then_some((Kind::Tool, t))
        }
        "tool_out" => Some((Kind::ToolOut, e["tail"].as_str()?.chars().take(TOOL_OUT_CHARS).collect())),
        _ => None,
    }
}

/// The byte ranges of the items of a chat file's top-level `events` array, found without reading the rest: a hit
/// reads only the messages it shows. Their positions are `chat_read`'s (every event the app keeps has a kind).
fn event_ranges(b: &[u8]) -> Option<Vec<(usize, usize)>> {
    let ws = |mut i: usize| {
        while b.get(i).is_some_and(|c| c.is_ascii_whitespace()) {
            i += 1;
        }
        i
    };
    let mut i = ws(0);
    if *b.get(i)? != b'{' {
        return None;
    }
    i += 1;
    loop {
        i = ws(i);
        match *b.get(i)? {
            b',' => {
                i += 1;
                continue;
            }
            b'"' => {}
            _ => return None,
        }
        let key_at = i;
        i = skip_string(b, i)?;
        let key = &b[key_at..i];
        i = ws(i);
        if *b.get(i)? != b':' {
            return None;
        }
        i = ws(i + 1);
        if key != b"\"events\"" {
            i = skip_value(b, i)?;
            continue;
        }
        if *b.get(i)? != b'[' {
            return None;
        }
        i += 1;
        let mut out = Vec::new();
        loop {
            i = ws(i);
            match *b.get(i)? {
                b']' => return Some(out),
                b',' => i += 1,
                _ => {
                    let at = i;
                    i = skip_value(b, i)?;
                    out.push((at, i));
                }
            }
        }
    }
}

/// Past a JSON string starting at `i` (its opening quote).
fn skip_string(b: &[u8], mut i: usize) -> Option<usize> {
    i += 1;
    loop {
        match *b.get(i)? {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
}

/// Past the JSON value starting at `i`.
fn skip_value(b: &[u8], mut i: usize) -> Option<usize> {
    match *b.get(i)? {
        b'"' => skip_string(b, i),
        b'{' | b'[' => {
            let mut depth = 0usize;
            loop {
                match *b.get(i)? {
                    b'"' => i = skip_string(b, i)?,
                    b'{' | b'[' => {
                        depth += 1;
                        i += 1;
                    }
                    b'}' | b']' => {
                        depth -= 1;
                        i += 1;
                        if depth == 0 {
                            return Some(i);
                        }
                    }
                    _ => i += 1,
                }
            }
        }
        _ => {
            while b.get(i).is_some_and(|c| !matches!(c, b',' | b'}' | b']') && !c.is_ascii_whitespace()) {
                i += 1;
            }
            Some(i)
        }
    }
}

/// A chat file's events, read one at a time as asked for.
struct Log {
    bytes: Vec<u8>,
    ranges: Vec<(usize, usize)>,
}

impl Log {
    fn read(path: &Path) -> Option<Log> {
        let bytes = fs::read(path).ok()?;
        let ranges = event_ranges(&bytes)?;
        Some(Log { bytes, ranges })
    }
    fn len(&self) -> usize {
        self.ranges.len()
    }
    fn get(&self, i: usize) -> Option<Value> {
        let (a, b) = *self.ranges.get(i)?;
        serde_json::from_slice(&self.bytes[a..b]).ok()
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Meta {
    title: String,
    project: Option<String>,
    updated: u64,
    archived: bool,
    helper: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct UnitMeta {
    index: u32,
    kind: Kind,
    at: u64,
    len: u32,
}

/// A chat's file as the index knows it: (modified, in nanoseconds since 1970; length).
type Stamp = (u64, u64);

/// One chat's words: what its cache file holds.
#[derive(Debug)]
struct Built {
    stamp: Stamp,
    meta: Meta,
    units: Vec<UnitMeta>,
    /// The words, one after another (as the cache file keeps them: `terms` says where each is).
    words: String,
    /// Each word: its bytes in `words`, and its documents in `posts` (start, count).
    terms: Vec<Term>,
    /// For each word in turn, the documents it is in: `document << 8 | times` (times capped at 255).
    posts: Vec<u32>,
    /// Each word's shard of the merged map.
    shards: Vec<u8>,
}

#[derive(Clone, Copy, Debug)]
struct Term {
    at: u32,
    end: u32,
    start: u32,
    len: u32,
}

/// How many pieces the merged map is in: the first load fills them on as many threads.
const SHARDS: usize = 16;

fn shard_of(word: &str) -> u8 {
    let mut h = Fx::default();
    h.write(word.as_bytes());
    (h.finish() % SHARDS as u64) as u8
}

fn pack(unit: u32, tf: u32) -> u32 {
    (unit << 8) | tf.min(255)
}

/// When a chat began, from its id (`c<ms>-<n>`).
fn created_of(id: &str) -> Option<u64> {
    let digits: String = id.strip_prefix('c')?.chars().take_while(char::is_ascii_digit).collect();
    (digits.len() >= 10).then(|| digits.parse::<u64>().ok().map(|ms| ms / 1000)).flatten()
}

fn title_of(d: &Value) -> String {
    d["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).unwrap_or("Chat").to_string()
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
    let mut units = Vec::new();
    let mut by_word: FxMap<String, Vec<u32>> = FxMap::default();
    let mut tf: FxMap<String, u32> = FxMap::default();
    let mut add = |units: &mut Vec<UnitMeta>, index: u32, kind: Kind, at: u64, text: &str| {
        let toks = tokens(text);
        if toks.is_empty() {
            return;
        }
        let u = units.len() as u32;
        let len = toks.len() as u32;
        for t in toks {
            *tf.entry(t).or_default() += 1;
        }
        for (t, n) in tf.drain() {
            match by_word.get_mut(t.as_str()) {
                Some(list) => list.push(pack(u, n)),
                None => {
                    by_word.insert(t, vec![pack(u, n)]);
                }
            }
        }
        units.push(UnitMeta { index, kind, at, len });
    };
    add(&mut units, TITLE_INDEX, Kind::Title, updated, &meta.title);
    let mut at = created_of(id).unwrap_or(updated);
    for (i, e) in d["events"].as_array().into_iter().flatten().enumerate() {
        if let Some(t) = e["t"].as_f64().filter(|t| *t > 0.0) {
            at = t as u64;
        }
        if let Some((kind, text)) = unit_text(e) {
            add(&mut units, i as u32, kind, at, &text);
        }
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

/// A chat's words as its cache file keeps them: JSON, with the documents (`index.kind.at.len,…`) and the words
/// (`word:document.times,…;…`) each in one string, which reads many times faster than arrays of numbers. Words are
/// letters and digits only, so the separators never occur in them.
fn to_json(b: &Built) -> Value {
    use std::fmt::Write;
    let mut units = String::with_capacity(b.units.len() * 16);
    for u in &b.units {
        let _ = write!(units, "{}.{}.{}.{},", u.index, u.kind.code(), u.at, u.len);
    }
    let mut terms = String::with_capacity(b.words.len() + b.posts.len() * 6);
    for t in &b.terms {
        terms.push_str(&b.words[t.at as usize..t.end as usize]);
        terms.push(':');
        for p in &b.posts[t.start as usize..(t.start + t.len) as usize] {
            let _ = write!(terms, "{}.{},", p >> 8, p & 0xff);
        }
        terms.push(';');
    }
    json!({"v": CACHE_VERSION, "mtime": b.stamp.0, "len": b.stamp.1, "title": b.meta.title, "project": b.meta.project, "updated": b.meta.updated,
           "archived": b.meta.archived, "helper": b.meta.helper, "units": units, "terms": terms})
}

/// The numbers in `s` (anything else separates them).
fn numbers(s: &[u8], out: &mut Vec<u64>) {
    out.clear();
    let (mut n, mut any) = (0u64, false);
    for &c in s {
        if c.is_ascii_digit() {
            n = n.wrapping_mul(10).wrapping_add((c - b'0') as u64);
            any = true;
        } else if any {
            out.push(n);
            n = 0;
            any = false;
        }
    }
    if any {
        out.push(n);
    }
}

fn from_json(v: &Value) -> Option<Built> {
    if v["v"].as_u64()? != CACHE_VERSION {
        return None;
    }
    let meta = Meta {
        title: v["title"].as_str()?.to_string(),
        project: v["project"].as_str().map(str::to_string),
        updated: v["updated"].as_u64()?,
        archived: v["archived"].as_bool()?,
        helper: v["helper"].as_bool()?,
    };
    let mut nums = Vec::new();
    numbers(v["units"].as_str()?.as_bytes(), &mut nums);
    if nums.len() % 4 != 0 {
        return None;
    }
    let mut units = Vec::with_capacity(nums.len() / 4);
    for c in nums.chunks_exact(4) {
        units.push(UnitMeta { index: c[0] as u32, kind: Kind::of(c[1])?, at: c[2], len: c[3] as u32 });
    }
    // the words stay where they are in the cache's string: `terms` points into it
    let Value::String(words) = &v["terms"] else { return None };
    let bytes = words.as_bytes();
    let (mut terms, mut posts, mut shards) = (Vec::new(), Vec::new(), Vec::new());
    let mut i = 0usize;
    while i < bytes.len() {
        let at = i;
        while i < bytes.len() && bytes[i] != b':' {
            i += 1;
        }
        if i == at || i == bytes.len() {
            return None;
        }
        let end = i;
        i += 1;
        let start = posts.len();
        let (mut n, mut first, mut any) = (0u32, None::<u32>, false);
        while i < bytes.len() && bytes[i] != b';' {
            let c = bytes[i];
            if c.is_ascii_digit() {
                n = n.wrapping_mul(10).wrapping_add((c - b'0') as u32);
                any = true;
            } else if any {
                match first.take() {
                    None => first = Some(n),
                    Some(u) => {
                        if u as usize >= units.len() {
                            return None;
                        }
                        posts.push(pack(u, n));
                    }
                }
                n = 0;
                any = false;
            }
            i += 1;
        }
        if any || first.is_some() {
            return None;
        }
        i += 1;
        terms.push(Term { at: at as u32, end: end as u32, start: start as u32, len: (posts.len() - start) as u32 });
        shards.push(shard_of(&words[at..end]));
    }
    Some(Built { stamp: (v["mtime"].as_u64()?, v["len"].as_u64()?), meta, units, words: words.clone(), terms, posts, shards })
}

fn stamp_of(path: &Path) -> Option<Stamp> {
    let m = fs::metadata(path).ok()?;
    if !m.is_file() {
        return None;
    }
    let mtime = m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos() as u64;
    Some((mtime, m.len()))
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// A chat id as a file name (nothing that leaves the folder).
fn id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= 80 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

// ------------------------------------------------------------------------------------------------- the index

struct Entry {
    id: String,
    stamp: Stamp,
    meta: Meta,
    units: Vec<UnitMeta>,
    /// Its words' documents (`Block` says which are whose).
    posts: Vec<u32>,
}

/// One word's documents in one chat: `posts[start..start + len]` of the chat in `slot`.
#[derive(Clone, Copy)]
struct Block {
    slot: u32,
    start: u32,
    len: u32,
}

/// A chat's words: from its cache when that was made from this very file, else made again (and kept).
fn load_or_build(chats_dir: &Path, cache_dir: &Path, id: &str, stamp: Stamp) -> Option<Built> {
    let cache = cache_dir.join(format!("{id}.json"));
    if let Some(b) = read_json(&cache).and_then(|v| from_json(&v)).filter(|b| b.stamp == stamp) {
        return Some(b);
    }
    let path = chats_dir.join(format!("{id}.json"));
    let d = read_json(&path)?;
    if !d.is_object() {
        return None;
    }
    // (the file may have changed while it was read: the stamp after reading is the one kept)
    let stamp = stamp_of(&path).unwrap_or(stamp);
    let b = build(id, &d, stamp);
    let _ = paths::write_atomic_file(&cache, to_json(&b).to_string().as_bytes(), false);
    Some(b)
}

/// Many chats' words, read or made on a few threads at once (the first load, a rebuild).
fn load_many(chats_dir: &Path, cache_dir: &Path, todo: Vec<(String, Stamp)>) -> Vec<(String, Option<Built>)> {
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).clamp(1, 8);
    if todo.len() < 16 || threads == 1 {
        return todo.into_iter().map(|(id, st)| {
            let b = load_or_build(chats_dir, cache_dir, &id, st);
            (id, b)
        }).collect();
    }
    let per = todo.len().div_ceil(threads);
    std::thread::scope(|sc| {
        let handles: Vec<_> = todo
            .chunks(per)
            .map(|chunk| sc.spawn(move || chunk.iter().map(|(id, st)| (id.clone(), load_or_build(chats_dir, cache_dir, id, *st))).collect::<Vec<_>>()))
            .collect();
        handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    })
}

/// The merged index over one folder of chats.
pub(crate) struct Index {
    chats_dir: PathBuf,
    cache_dir: PathBuf,
    /// Chat id → its slot.
    by_id: HashMap<String, u32>,
    /// Each slot's chat; None once it left (its blocks go at the next compaction).
    slots: Vec<Option<Entry>>,
    /// Word → its blocks, in `SHARDS` pieces by the word's hash.
    postings: Vec<FxMap<String, Vec<Block>>>,
    units: u64,
    lens: u64,
    dead: usize,
    loaded: bool,
}

impl Index {
    pub(crate) fn new(chats_dir: PathBuf, cache_dir: PathBuf) -> Index {
        Index { chats_dir, cache_dir, by_id: HashMap::new(), slots: Vec::new(), postings: (0..SHARDS).map(|_| FxMap::default()).collect(), units: 0, lens: 0, dead: 0, loaded: false }
    }

    fn chat_path(&self, id: &str) -> PathBuf {
        self.chats_dir.join(format!("{id}.json"))
    }

    fn blocks(&self, word: &str) -> Option<&Vec<Block>> {
        self.postings[shard_of(word) as usize].get(word)
    }

    fn insert(&mut self, id: &str, b: Built) {
        self.insert_many(vec![(id.to_string(), b)]);
    }

    /// Chats added (each replacing what it was): their words merged into the shards, on several threads when many.
    fn insert_many(&mut self, list: Vec<(String, Built)>) {
        let mut words: Vec<(u32, String, Vec<Term>, Vec<u8>)> = Vec::with_capacity(list.len());
        for (id, b) in list {
            self.remove(&id);
            let slot = self.slots.len() as u32;
            self.units += b.units.len() as u64;
            self.lens += b.units.iter().map(|u| u.len as u64).sum::<u64>();
            self.slots.push(Some(Entry { id: id.clone(), stamp: b.stamp, meta: b.meta, units: b.units, posts: b.posts }));
            self.by_id.insert(id, slot);
            words.push((slot, b.words, b.terms, b.shards));
        }
        let fill = |maps: &mut [(usize, &mut FxMap<String, Vec<Block>>)]| {
            let mut mine = [usize::MAX; SHARDS];
            for (k, (shard, _)) in maps.iter().enumerate() {
                mine[*shard] = k;
            }
            for (slot, w, terms, shards) in &words {
                for (t, sh) in terms.iter().zip(shards) {
                    let k = mine[*sh as usize];
                    if k == usize::MAX {
                        continue;
                    }
                    let word = &w[t.at as usize..t.end as usize];
                    let block = Block { slot: *slot, start: t.start, len: t.len };
                    let map = &mut maps[k].1;
                    match map.get_mut(word) {
                        Some(v) => v.push(block),
                        None => {
                            map.insert(word.to_string(), vec![block]);
                        }
                    }
                }
            }
        };
        let threads = if words.len() < 16 { 1 } else { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).clamp(1, 8) };
        let mut maps: Vec<(usize, &mut FxMap<String, Vec<Block>>)> = self.postings.iter_mut().enumerate().collect();
        if threads == 1 {
            fill(&mut maps);
        } else {
            let per = SHARDS.div_ceil(threads);
            std::thread::scope(|sc| {
                for chunk in maps.chunks_mut(per) {
                    sc.spawn(|| fill(chunk));
                }
            });
        }
    }

    fn remove(&mut self, id: &str) {
        let Some(slot) = self.by_id.remove(id) else { return };
        if let Some(e) = self.slots[slot as usize].take() {
            self.units -= e.units.len() as u64;
            self.lens -= e.units.iter().map(|u| u.len as u64).sum::<u64>();
            self.dead += 1;
        }
        if self.dead > 64 && self.dead * 4 > self.slots.len() {
            self.compact();
        }
    }

    /// The blocks of chats that left are dropped.
    fn compact(&mut self) {
        let slots = &self.slots;
        for map in &mut self.postings {
            map.retain(|_, list| {
                list.retain(|b| slots[b.slot as usize].is_some());
                !list.is_empty()
            });
        }
        self.dead = 0;
    }

    /// One chat looked at again: indexed as its file is now, or dropped when it has none.
    pub(crate) fn reindex(&mut self, id: &str) {
        if !id_ok(id) {
            return;
        }
        match stamp_of(&self.chat_path(id)) {
            None => self.remove(id),
            Some(stamp) => {
                let same = self.by_id.get(id).and_then(|s| self.slots[*s as usize].as_ref()).is_some_and(|e| e.stamp == stamp);
                if !same {
                    match load_or_build(&self.chats_dir, &self.cache_dir, id, stamp) {
                        Some(b) => self.insert(id, b),
                        None => self.remove(id),
                    }
                }
            }
        }
    }

    /// The folder looked over (a stat of each chat): new and changed chats indexed, those gone dropped. The first
    /// time, every chat is read (from its cache when that is current).
    pub(crate) fn refresh(&mut self) {
        let mut present: HashSet<String> = HashSet::new();
        let mut todo: Vec<(String, Stamp)> = Vec::new();
        if let Ok(rd) = fs::read_dir(&self.chats_dir) {
            for ent in rd.flatten() {
                let name = ent.file_name();
                let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".json")) else { continue };
                if !id_ok(id) {
                    continue;
                }
                // (deleted/ is a folder: never read)
                let Some(stamp) = stamp_of(&ent.path()) else { continue };
                present.insert(id.to_string());
                let same = self.by_id.get(id).and_then(|s| self.slots[*s as usize].as_ref()).is_some_and(|e| e.stamp == stamp);
                if !same {
                    todo.push((id.to_string(), stamp));
                }
            }
        }
        let mut fresh = Vec::new();
        for (id, b) in load_many(&self.chats_dir, &self.cache_dir, todo) {
            match b {
                Some(b) => fresh.push((id, b)),
                None => self.remove(&id),
            }
        }
        if !fresh.is_empty() {
            self.insert_many(fresh);
        }
        let gone: Vec<String> = self.by_id.keys().filter(|id| !present.contains(*id)).cloned().collect();
        for id in gone {
            self.remove(&id);
        }
        if !self.loaded {
            self.loaded = true;
            self.prune_cache(&present);
        }
    }

    /// Cache files of chats that are neither saved nor deleted (erased by hand) go.
    fn prune_cache(&self, present: &HashSet<String>) {
        let Ok(rd) = fs::read_dir(&self.cache_dir) else { return };
        let deleted = self.chats_dir.join("deleted");
        for ent in rd.flatten() {
            let name = ent.file_name();
            let Some(name) = name.to_str() else { continue };
            let Some(id) = name.strip_suffix(".json") else {
                // a write that never finished
                if name.contains(".tmp.") {
                    let _ = fs::remove_file(ent.path());
                }
                continue;
            };
            if !present.contains(id) && !deleted.join(name).exists() && !self.chat_path(id).exists() {
                let _ = fs::remove_file(ent.path());
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.by_id.len()
    }

    fn chat_allowed(&self, e: &Entry, q: &Query) -> bool {
        if e.meta.helper && !q.include_helpers {
            return false;
        }
        if q.exclude.iter().any(|x| x == &e.id) {
            return false;
        }
        match &q.project {
            None => true,
            Some(None) => e.meta.project.is_none(),
            Some(Some(p)) => e.meta.project.as_deref().is_some_and(|x| crate::projects::same(p, x)),
        }
    }

    fn unit_allowed(u: &UnitMeta, q: &Query) -> bool {
        u.kind.is_for(q.role) && q.since.is_none_or(|s| u.at >= s) && q.until.is_none_or(|t| u.at <= t)
    }

    /// The chats ranked: (slot, score, best unit) and whether only some of the words were found.
    fn rank(&self, q: &Query) -> (Vec<(u32, f64, u32)>, bool) {
        let terms = query_terms(&q.text);
        if terms.is_empty() || self.units == 0 {
            return (Vec::new(), false);
        }
        let n_units = self.units as f64;
        let avg = (self.lens as f64 / n_units).max(1.0);
        let mut ok_chat: Vec<Option<bool>> = vec![None; self.slots.len()];
        let mut unit_scores: HashMap<(u32, u32), f64> = HashMap::new();
        let mut masks: HashMap<u32, u64> = HashMap::new();
        for (j, t) in terms.iter().enumerate() {
            let Some(list) = self.blocks(t) else { continue };
            let df = list.iter().filter(|b| self.slots[b.slot as usize].is_some()).map(|b| b.len as u64).sum::<u64>() as f64;
            if df == 0.0 {
                continue;
            }
            let idf = (1.0 + (n_units - df + 0.5) / (df + 0.5)).ln();
            for b in list {
                let Some(e) = self.slots[b.slot as usize].as_ref() else { continue };
                let allowed = *ok_chat[b.slot as usize].get_or_insert_with(|| self.chat_allowed(e, q));
                if !allowed {
                    continue;
                }
                for &p in &e.posts[b.start as usize..(b.start + b.len) as usize] {
                    let unit = p >> 8;
                    let u = &e.units[unit as usize];
                    if !Self::unit_allowed(u, q) {
                        continue;
                    }
                    let tf = (p & 0xff) as f64;
                    let mut s = idf * tf * (K1 + 1.0) / (tf + K1 * (1.0 - B + B * u.len as f64 / avg));
                    if u.kind == Kind::Title {
                        s *= TITLE_BOOST;
                    }
                    *unit_scores.entry((b.slot, unit)).or_default() += s;
                    *masks.entry(b.slot).or_default() |= 1 << j;
                }
            }
        }
        let all = if terms.len() >= 64 { u64::MAX } else { (1u64 << terms.len()) - 1 };
        let used_or = !masks.values().any(|m| *m == all);
        // each chat's best and second best documents
        let mut best: HashMap<u32, (f64, u32, f64)> = HashMap::new();
        for ((slot, unit), s) in unit_scores {
            if !used_or && masks.get(&slot) != Some(&all) {
                continue;
            }
            let b = best.entry(slot).or_insert((0.0, unit, 0.0));
            if s > b.0 || (s == b.0 && unit < b.1) {
                b.2 = b.0;
                b.0 = s;
                b.1 = unit;
            } else if s > b.2 {
                b.2 = s;
            }
        }
        let now = paths::now_secs() as u64;
        let recency = |slot: u32| -> f64 {
            let u = self.slots[slot as usize].as_ref().map(|e| e.meta.updated).unwrap_or(0);
            if u == 0 {
                return 1.0;
            }
            let age_days = now.saturating_sub(u) as f64 / 86_400.0;
            // Smooth +15% recency boost over a 14-day exponential decay (evaluates to exact 1.0 for ancient dates).
            1.0 + 0.15 * (-age_days / 14.0).exp()
        };
        let mut ranked: Vec<(u32, f64, u32)> = best
            .into_iter()
            .map(|(slot, (b, unit, second))| (slot, (b + SECOND_BEST * second) * recency(slot), unit))
            .collect();
        let updated = |slot: u32| self.slots[slot as usize].as_ref().map(|e| e.meta.updated).unwrap_or(0);
        let id = |slot: u32| self.slots[slot as usize].as_ref().map(|e| e.id.as_str()).unwrap_or("");
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| updated(b.0).cmp(&updated(a.0))).then_with(|| id(b.0).cmp(id(a.0))));
        (ranked, used_or)
    }

    /// The search itself, on the index as it is (no look at the folder: `search` does that).
    pub(crate) fn find(&self, q: &Query) -> (Vec<Hit>, bool) {
        let (ranked, used_or) = self.rank(q);
        let terms: HashSet<String> = query_terms(&q.text).into_iter().collect();
        let limit = if q.limit == 0 { 10 } else { q.limit };
        let mut hits = Vec::new();
        for (slot, score, unit) in ranked {
            if hits.len() >= limit {
                break;
            }
            let Some(e) = self.slots[slot as usize].as_ref() else { continue };
            // the file is read for the words shown: a chat that left meanwhile is never answered
            let Some(log) = Log::read(&self.chat_path(&e.id)) else { continue };
            let mut u = e.units[unit as usize];
            // the title alone matched: the chat's best message for the words, else its first
            if u.kind == Kind::Title {
                if let Some(other) = self.best_message(slot, e, q, &terms) {
                    u = other;
                }
            }
            let (kind, text) = if u.kind == Kind::Title {
                (Kind::Title, e.meta.title.clone())
            } else {
                log.get(u.index as usize).and_then(|ev| unit_text(&ev)).unwrap_or((u.kind, String::new()))
            };
            let (snippet, marks) = snippet_of(&text, &terms);
            let index = if u.kind == Kind::Title { 0 } else { u.index as usize };
            let around = hits.is_empty().then(|| around_of(&log, index, u.kind != Kind::Title, &terms));
            hits.push(Hit { chat: e.id.clone(), title: e.meta.title.clone(), project: e.meta.project.clone(), at: u.at, index, snippet, around, kind: kind.name(),
                            archived: e.meta.archived, helper: e.meta.helper, marks, score, updated: e.meta.updated });
        }
        (hits, used_or)
    }

    /// The chat's message with the most of the words (for a chat only its title matched).
    fn best_message(&self, slot: u32, e: &Entry, q: &Query, terms: &HashSet<String>) -> Option<UnitMeta> {
        let mut score: HashMap<u32, u32> = HashMap::new();
        for t in terms {
            for b in self.blocks(t).into_iter().flatten().filter(|b| b.slot == slot) {
                for &p in &e.posts[b.start as usize..(b.start + b.len) as usize] {
                    let u = &e.units[(p >> 8) as usize];
                    if u.kind != Kind::Title && Self::unit_allowed(u, q) {
                        *score.entry(p >> 8).or_default() += 1;
                    }
                }
            }
        }
        score.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0))).map(|(u, _)| e.units[u as usize])
    }
}

/// Strip noisy inline markdown delimiters and flatten whitespace into a single readable snippet line.
fn clean_snippet_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(4096));
    let mut prev_space = true;
    for line in text.lines() {
        let trimmed = line.trim_start().trim_start_matches('#').trim_start_matches('>').trim_start();
        let mut chars = trimmed.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '`' {
                continue;
            }
            if (c == '*' || c == '_') && chars.peek() == Some(&c) {
                chars.next();
                continue;
            }
            if c.is_whitespace() {
                if !prev_space {
                    out.push(' ');
                    prev_space = true;
                }
            } else {
                out.push(c);
                prev_space = false;
            }
        }
        if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    while out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Up to 200 characters of `text` on one line around its first matched word, snapped to word boundaries, with marks.
fn snippet_of(text: &str, terms: &HashSet<String>) -> (String, Vec<[usize; 2]>) {
    let flat = clean_snippet_text(text);
    let chars: Vec<char> = flat.chars().collect();
    let total = chars.len();
    let first = spans(&flat).into_iter().find(|(t, _, _)| terms.contains(t)).map(|(_, at, _)| flat[..at].chars().count()).unwrap_or(0);
    let mut start = if total <= SNIPPET_CHARS { 0 } else { first.saturating_sub(60).min(total - SNIPPET_CHARS) };
    // Snap start forward to the next word boundary if one is within 18 chars and before the matched token.
    if start > 0 && start < first {
        if let Some(off) = chars[start..first.min(start + 18)].iter().position(|c| *c == ' ') {
            if start + off + 1 <= first {
                start += off + 1;
            }
        }
    }
    let avail = SNIPPET_CHARS - usize::from(start > 0);
    let mut end = (start + avail).min(total);
    let cut_end = end < total;
    if cut_end {
        end = (start + avail.saturating_sub(1)).min(total);
        // Snap end back to a word boundary if one is within 18 chars and still past the matched token.
        let floor = end.saturating_sub(18).max(first + 1);
        if floor < end {
            if let Some(off) = chars[floor..end].iter().rposition(|c| *c == ' ') {
                end = floor + off;
            }
        }
    }
    let mut s = String::with_capacity(SNIPPET_CHARS + 4);
    if start > 0 {
        s.push('…');
    }
    s.extend(&chars[start..end]);
    if cut_end {
        s.push('…');
    }
    let marks = marks_in(&s, terms);
    (s, marks)
}

/// Where the matched words are in `s`, as [start, end) in UTF-16 code units, joined where they touch.
pub fn marks_in(s: &str, terms: &HashSet<String>) -> Vec<[usize; 2]> {
    let utf16 = |byte: usize| s[..byte].encode_utf16().count();
    let mut out: Vec<[usize; 2]> = Vec::new();
    for (t, a, b) in spans(s) {
        if !terms.contains(&t) {
            continue;
        }
        let (a, b) = (utf16(a), utf16(b));
        match out.last_mut() {
            Some(last) if a <= last[1] => last[1] = last[1].max(b),
            _ => out.push([a, b]),
        }
    }
    out
}

/// The top hit's matched message with 3 messages (the user's or the AI's words) before it and 3 after.
fn around_of(log: &Log, index: usize, matched: bool, terms: &HashSet<String>) -> Vec<Value> {
    let message = |i: usize| -> Option<(Kind, String)> {
        let e = log.get(i)?;
        matches!(e["kind"].as_str(), Some("user" | "text")).then_some(())?;
        unit_text(&e).filter(|(_, t)| !t.trim().is_empty())
    };
    let item = |i: usize, kind: Kind, text: String, me: bool| -> Value {
        let total = text.chars().count();
        let shown: String = text.chars().take(AROUND_CHARS).collect();
        let mut v = json!({"index": i, "kind": kind.name(), "role": if kind == Kind::User { "user" } else { "ai" }, "text": shown, "truncated": total > AROUND_CHARS});
        if me {
            v["match"] = json!(true);
            v["marks"] = json!(marks_in(v["text"].as_str().unwrap_or(""), terms));
        }
        v
    };
    let before: Vec<(usize, Kind, String)> = (0..index.min(log.len())).rev().filter_map(|i| message(i).map(|(k, t)| (i, k, t))).take(AROUND).collect();
    let after: Vec<(usize, Kind, String)> = (index + 1..log.len()).filter_map(|i| message(i).map(|(k, t)| (i, k, t))).take(AROUND).collect();
    let mut out: Vec<Value> = before.into_iter().rev().map(|(i, k, t)| item(i, k, t, false)).collect();
    if matched {
        if let Some((k, t)) = log.get(index).and_then(|e| unit_text(&e)) {
            out.push(item(index, k, t, true));
        }
    }
    out.extend(after.into_iter().map(|(i, k, t)| item(i, k, t, false)));
    out
}

// --------------------------------------------------------------------------------------------- the app's index

static INDEX: LazyLock<Mutex<Index>> = LazyLock::new(|| Mutex::new(Index::new(paths::work("chats"), paths::work("chat-index"))));
/// Chats saved and waiting to be indexed again: when.
static PENDING: LazyLock<Mutex<HashMap<String, Instant>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static WORKER: Once = Once::new();

fn index() -> MutexGuard<'static, Index> {
    INDEX.lock().unwrap_or_else(|e| e.into_inner())
}

fn pending() -> MutexGuard<'static, HashMap<String, Instant>> {
    PENDING.lock().unwrap_or_else(|e| e.into_inner())
}

/// The thread that indexes saved chats again once their 5 s are up.
fn start_worker() {
    WORKER.call_once(|| {
        let _ = std::thread::Builder::new().name("chat-index".into()).spawn(|| loop {
            std::thread::sleep(Duration::from_millis(500));
            let now = Instant::now();
            let due: Vec<String> = {
                let mut p = pending();
                let due: Vec<String> = p.iter().filter(|(_, at)| **at <= now).map(|(id, _)| id.clone()).collect();
                due.iter().for_each(|id| {
                    p.remove(id);
                });
                due
            };
            if due.is_empty() {
                continue;
            }
            let mut ix = index();
            // (before the first search there is nothing to keep current: the first load reads every chat)
            if ix.loaded {
                due.iter().for_each(|id| ix.reindex(id));
            }
        });
    });
}

/// Search every saved chat (the folder looked over first).
pub fn search(q: &Query) -> (Vec<Hit>, bool) {
    let mut ix = index();
    ix.refresh();
    ix.find(q)
}

/// `Agent::save` wrote this chat: it is indexed again 5 s after the first such save.
pub fn note_saved(id: &str) {
    if !id_ok(id) {
        return;
    }
    pending().entry(id.to_string()).or_insert_with(|| Instant::now() + DEBOUNCE);
    start_worker();
}

/// The chat moved to `chats/deleted/` (or to another computer): it leaves search at once.
pub fn note_deleted(id: &str) {
    pending().remove(id);
    index().remove(id);
}

/// The chat came back from `chats/deleted/`: it is found again at once.
pub fn note_restored(id: &str) {
    let mut ix = index();
    if ix.loaded {
        ix.reindex(id);
    }
}

/// At launch: every chat read (from the cache) on a thread of its own, so the first search is quick.
pub fn warm() {
    let _ = std::thread::Builder::new().name("chat-index-warm".into()).spawn(|| {
        index().refresh();
        paths::return_freed_memory();
        start_worker();
    });
}

/// A chat's hit as the tools and the page show it.
pub fn hit_json(h: &Hit) -> Value {
    let mut v = json!({"chatId": h.chat, "title": h.title, "project": h.project, "at": h.at, "updated": h.updated, "index": h.index, "kind": h.kind,
                       "role": if h.kind == "user" { "user" } else if h.kind == "title" { "title" } else { "ai" }, "snippet": h.snippet, "marks": h.marks,
                       "archived": h.archived, "score": (h.score * 1000.0).round() / 1000.0});
    if h.helper {
        v["helper"] = json!(true);
    }
    if let Some(a) = &h.around {
        v["around"] = json!(a);
    }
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

