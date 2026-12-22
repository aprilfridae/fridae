//! Past-chat search: BM25 ranked index over saved chats (docs/superpowers/specs/2026-12-02-learning-loop-design.md §6).
//! Indexes user/AI messages, tool steps, tool output tails, and chat titles (2x weight) into per-chat JSON caches
//! under `work/chat-index/<id>.json`. The index is read at the first search and brought up to date by each one; the
//! messages themselves stay in the chats' database, where the few that are shown are looked up.

use crate::{chat_db::ChatDb, paths, store_util::FxMap};
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    fs,
    ops::ControlFlow,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex, MutexGuard},
};

const K1: f64 = 1.2;
const B: f64 = 0.75;
const TITLE_BOOST: f64 = 2.0;
const SECOND_BEST: f64 = 0.3;
const TOOL_OUT_CHARS: usize = 2_000;
/// Maximum snippet length in characters.
pub const SNIPPET_CHARS: usize = 200;
const AROUND: usize = 3;
const AROUND_CHARS: usize = 1_500;
const MAX_TERMS: usize = 32;
const CACHE_VERSION: u64 = 4;
const TITLE_INDEX: u32 = u32::MAX;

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
#[cfg(test)]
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

#[derive(Clone, Debug, PartialEq)]
struct Meta { title: String, project: Option<String>, updated: u64, archived: bool, helper: bool }

#[derive(Clone, Copy, Debug, PartialEq)]
struct UnitMeta { index: u32, kind: Kind, at: u64, len: u32 }

type Stamp = (u64, u64);

/// One chat's words: each `terms` entry is a word (its place in `words`, which are in order) and the units it is in
/// (its place in `posts`, see `pack`).
#[derive(Debug)]
struct Built { stamp: Stamp, meta: Meta, units: Vec<UnitMeta>, words: String, terms: Vec<Term>, posts: Vec<u32> }

#[derive(Clone, Copy, Debug)]
struct Term { at: u32, end: u32, start: u32, len: u32 }

impl Built {
    fn word(&self, t: &Term) -> &str { &self.words[t.at as usize..t.end as usize] }
    fn places(&self, word: &str) -> &[u32] {
        self.terms.binary_search_by(|t| self.word(t).cmp(word)).map_or(&[], |i| {
            let t = self.terms[i];
            &self.posts[t.start as usize..(t.start + t.len) as usize]
        })
    }
    fn add(&mut self, word: &str, places: impl IntoIterator<Item = u32>) {
        let (at, start) = (self.words.len() as u32, self.posts.len() as u32);
        self.words.push_str(word);
        self.posts.extend(places);
        self.terms.push(Term { at, end: self.words.len() as u32, start, len: self.posts.len() as u32 - start });
    }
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
    let mut by_word: Vec<_> = by_word.into_iter().collect();
    by_word.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    let mut built = Built { stamp, meta, units, words: String::new(), terms: Vec::with_capacity(by_word.len()), posts: Vec::new() };
    for (word, list) in by_word { built.add(&word, list); }
    built
}

fn to_json(b: &Built) -> Value {
    use std::fmt::Write;
    let mut units = String::with_capacity(b.units.len() * 16);
    for u in &b.units { let _ = write!(units, "{}.{}.{}.{},", u.index, u.kind.code(), u.at, u.len); }
    let mut terms = String::with_capacity(b.words.len() + b.posts.len() * 6);
    for t in &b.terms {
        terms.push_str(b.word(t));
        terms.push(':');
        for p in &b.posts[t.start as usize..(t.start + t.len) as usize] { let _ = write!(terms, "{}.{},", p >> 8, p & 0xff); }
        terms.push(';');
    }
    json!({"v": CACHE_VERSION, "mtime": b.stamp.0, "len": b.stamp.1, "title": b.meta.title, "project": b.meta.project, "updated": b.meta.updated,
           "archived": b.meta.archived, "helper": b.meta.helper, "units": units, "terms": terms})
}

/// The numbers in `text`, whatever stands between them.
fn numbers(text: &str) -> impl Iterator<Item = u64> { text.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()) }

/// A cached chat, unless it is of another version of the app or of the chat (`stamp`).
fn from_json(raw: &[u8], stamp: Stamp) -> Option<Built> {
    #[derive(serde::Deserialize)]
    struct Cache<'a> {
        v: u64, mtime: u64, len: u64, title: String, project: Option<String>, updated: u64, archived: bool, helper: bool,
        #[serde(borrow)]
        units: Cow<'a, str>,
        #[serde(borrow)]
        terms: Cow<'a, str>,
    }
    let c: Cache = serde_json::from_slice(raw).ok().filter(|c: &Cache| c.v == CACHE_VERSION && (c.mtime, c.len) == stamp)?;
    let nums: Vec<u64> = numbers(&c.units).collect();
    let units: Vec<_> = nums.chunks(4).map(|c| match *c {
        [index, kind, at, len] => Some(UnitMeta { index: index as u32, kind: Kind::of(kind)?, at, len: len as u32 }),
        _ => None,
    }).collect::<Option<_>>()?;
    let meta = Meta { title: c.title, project: c.project, updated: c.updated, archived: c.archived, helper: c.helper };
    let mut built = Built { stamp, meta, units, words: String::new(), terms: Vec::new(), posts: Vec::with_capacity(c.terms.len() / 6) };
    for entry in c.terms.split_terminator(';') {
        let (word, places) = entry.split_once(':').filter(|(w, _)| !w.is_empty())?;
        built.add(word, places.split_terminator(',').map_while(|p| {
            let (unit, tf) = p.split_once('.')?;
            Some(pack(unit.parse().ok()?, tf.parse().ok()?))
        }));
    }
    if built.posts.iter().any(|p| (p >> 8) as usize >= built.units.len()) { return None; }
    if !built.terms.is_sorted_by(|a, b| built.word(a) < built.word(b)) {
        let words = &built.words;
        built.terms.sort_unstable_by(|a, b| words[a.at as usize..a.end as usize].cmp(&words[b.at as usize..b.end as usize]));
    }
    Some(built)
}

fn id_ok(id: &str) -> bool { !id.is_empty() && id.len() <= 80 && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) }

// ------------------------------------------------------------------------------------------------- the index

struct Entry { id: String, words: Built, seen_gen: u64 }

fn load_or_build(chats_dir: &Path, cache_dir: &Path, id: &str, stamp: Stamp) -> Option<Built> {
    let cache = cache_dir.join(format!("{id}.json"));
    if let Some(b) = fs::read(&cache).ok().and_then(|raw| from_json(&raw, stamp))
    {
        return Some(b);
    }
    let store = ChatDb::for_dir(chats_dir);
    let d = store.read_chat_json(id)?;
    let b = build(id, &d, store.chat_stamp(id).unwrap_or(stamp));
    let _ = paths::write_atomic_file(&cache, to_json(&b).to_string().as_bytes(), false);
    Some(b)
}

fn worker_threads(count: usize) -> usize {
    if count < 16 { 1 } else { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).clamp(1, 8) }
}

fn load_many(chats_dir: &Path, cache_dir: &Path, todo: Vec<(String, Stamp)>) -> Vec<(String, Option<Built>)> {
    let threads = worker_threads(todo.len());
    if threads == 1 {
        return todo.into_iter().map(|(id, st)| { let b = load_or_build(chats_dir, cache_dir, &id, st); (id, b) }).collect();
    }
    let per = todo.len().div_ceil(threads);
    std::thread::scope(|sc| {
        let handles: Vec<_> = todo.chunks(per)
            .map(|c| sc.spawn(move || c.iter().map(|(id, st)| (id.clone(), load_or_build(chats_dir, cache_dir, id, *st))).collect::<Vec<_>>()))
            .collect();
        handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    })
}

/// The index over one folder of chats.
pub(crate) struct Index {
    chats_dir: PathBuf,
    cache_dir: PathBuf,
    by_id: FxMap<String, u32>,
    slots: Vec<Option<Entry>>,
    refresh_gen: u64,
    last_db_gen: u64,
    loaded: bool,
}

impl Index {
    pub(crate) fn new(chats_dir: PathBuf, cache_dir: PathBuf) -> Index {
        Index { chats_dir, cache_dir, by_id: FxMap::default(), slots: Vec::new(), refresh_gen: 0, last_db_gen: 0, loaded: false }
    }

    fn store(&self) -> std::sync::Arc<ChatDb> { ChatDb::for_dir(&self.chats_dir) }
    fn entries(&self) -> impl Iterator<Item = (u32, &Entry)> { self.slots.iter().enumerate().filter_map(|(i, e)| Some((i as u32, e.as_ref()?))) }

    fn insert(&mut self, id: &str, words: Built) {
        self.remove(id);
        let entry = Some(Entry { id: id.into(), words, seen_gen: self.refresh_gen });
        let slot = self.slots.iter().position(Option::is_none).unwrap_or(self.slots.len());
        if slot == self.slots.len() { self.slots.push(entry); } else { self.slots[slot] = entry; }
        self.by_id.insert(id.into(), slot as u32);
    }

    fn remove(&mut self, id: &str) {
        if let Some(slot) = self.by_id.remove(id) { self.slots[slot as usize] = None; }
    }

    fn reindex(&mut self, id: &str) {
        let found = self.store().chat_stamp(id).filter(|_| id_ok(id));
        match found.and_then(|stamp| load_or_build(&self.chats_dir, &self.cache_dir, id, stamp)) {
            Some(b) => self.insert(id, b),
            None => self.remove(id),
        }
    }

    /// Take in what changed since the last look: nothing is read while no chat was saved.
    pub(crate) fn refresh(&mut self) {
        let store = self.store();
        store.take_in_files();
        if self.loaded && store.generation() == self.last_db_gen { return; }
        self.last_db_gen = store.generation();
        self.refresh_gen += 1;
        let mut todo: Vec<(String, Stamp)> = Vec::new();
        for (id, stamp) in store.list_active_stamps().into_iter().filter(|(id, _)| id_ok(id)) {
            match self.by_id.get(&id).and_then(|&slot| self.slots[slot as usize].as_mut()) {
                Some(e) if e.words.stamp == stamp => e.seen_gen = self.refresh_gen,
                _ => todo.push((id, stamp)),
            }
        }
        let gone: Vec<String> = self.entries().filter(|(_, e)| e.seen_gen != self.refresh_gen).map(|(_, e)| e.id.clone()).collect();
        gone.iter().for_each(|id| self.remove(id));
        for (id, b) in load_many(&self.chats_dir, &self.cache_dir, todo) {
            if let Some(b) = b { self.insert(&id, b); }
        }
        if !self.loaded { self.loaded = true; self.prune_cache(); }
    }

    fn prune_cache(&self) {
        let Ok(rd) = fs::read_dir(&self.cache_dir) else { return };
        let store = self.store();
        for ent in rd.flatten() {
            let name = ent.file_name();
            let Some(name) = name.to_str() else { continue };
            match name.strip_suffix(".json") {
                None if name.contains(".tmp.") => { let _ = fs::remove_file(ent.path()); }
                Some(id) if !self.by_id.contains_key(id) && !store.exists_in_state(id, "deleted") && !store.exists_active(id) => {
                    let _ = fs::remove_file(ent.path());
                }
                _ => {}
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize { self.by_id.len() }

    fn chat_allowed(&self, e: &Entry, q: &Query) -> bool {
        let meta = &e.words.meta;
        if (meta.helper && !q.include_helpers) || q.exclude.iter().any(|x| x == &e.id) { return false; }
        match &q.project {
            None => true,
            Some(None) => meta.project.is_none(),
            Some(Some(p)) => meta.project.as_deref().is_some_and(|x| crate::projects::same(p, x)),
        }
    }

    fn unit_allowed(u: &UnitMeta, q: &Query) -> bool {
        u.kind.is_for(q.role) && q.since.is_none_or(|s| u.at >= s) && q.until.is_none_or(|t| u.at <= t)
    }

    #[cfg(test)]
    fn rank(&self, q: &Query) -> (Vec<(u32, f64, u32)>, bool) { self.rank_with_terms(q, &query_terms(&q.text)) }

    /// The chats that match, best first, each with its score and its best unit. The second value: no chat has every
    /// word, so these have some.
    fn rank_with_terms(&self, q: &Query, terms: &[String]) -> (Vec<(u32, f64, u32)>, bool) {
        let (mut units, mut lens) = (0usize, 0u64);
        for (_, e) in self.entries() {
            units += e.words.units.len();
            lens += e.words.units.iter().map(|u| u.len as u64).sum::<u64>();
        }
        if terms.is_empty() || units == 0 { return (Vec::new(), false); }
        let n_units = units as f64;
        let avg = (lens as f64 / n_units).max(1.0);
        let idf: Vec<f64> = terms.iter().map(|t| {
            let df = self.entries().map(|(_, e)| e.words.places(t).len()).sum::<usize>() as f64;
            (1.0 + (n_units - df + 0.5) / (df + 0.5)).ln()
        }).collect();
        let filter_units = q.role != Role::Any || q.since.is_some() || q.until.is_some();
        let now = paths::now_secs() as u64;
        // (every word is in the chat, then what is returned)
        let mut ranked: Vec<(bool, (u32, f64, u32))> = Vec::new();
        let mut scores: Vec<f64> = Vec::new();
        for (slot, e) in self.entries() {
            let places: Vec<&[u32]> = terms.iter().map(|t| e.words.places(t)).collect();
            if places.iter().all(|p| p.is_empty()) || !self.chat_allowed(e, q) { continue; }
            scores.clear();
            scores.resize(e.words.units.len(), 0.0);
            let mut words = 0;
            for (places, idf) in places.iter().zip(&idf) {
                let mut any = false;
                for &p in *places {
                    let (unit, tf) = ((p >> 8) as usize, (p & 0xff) as f64);
                    let u = &e.words.units[unit];
                    if filter_units && !Self::unit_allowed(u, q) { continue; }
                    let s = idf * tf * (K1 + 1.0) / (tf + K1 * (1.0 - B + B * u.len as f64 / avg));
                    scores[unit] += if u.kind == Kind::Title { s * TITLE_BOOST } else { s };
                    any = true;
                }
                words += usize::from(any);
            }
            let (mut best, mut second) = ((0.0f64, 0u32), 0.0f64);
            for (u, &s) in scores.iter().enumerate() {
                if s > best.0 { (second, best) = (best.0, (s, u as u32)); } else if s > second { second = s; }
            }
            if best.0 > 0.0 {
                let updated = e.words.meta.updated;
                let recent = if updated == 0 { 1.0 } else { 1.0 + 0.15 * (-(now.saturating_sub(updated) as f64 / 86_400.0) / 14.0).exp() };
                ranked.push((words == terms.len(), (slot, (best.0 + SECOND_BEST * second) * recent, best.1)));
            }
        }
        let used_or = !ranked.iter().any(|(all, _)| *all);
        let mut ranked: Vec<_> = ranked.into_iter().filter(|(all, _)| *all || used_or).map(|(_, hit)| hit).collect();
        let place = |slot: u32| self.slots[slot as usize].as_ref().map(|e| (e.words.meta.updated, e.id.as_str()));
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| place(b.0).cmp(&place(a.0))));
        (ranked, used_or)
    }

    pub(crate) fn find(&self, q: &Query) -> (Vec<Hit>, bool) {
        let terms = query_terms(&q.text);
        let (ranked, used_or) = self.rank_with_terms(q, &terms);
        let limit = if q.limit == 0 { 10 } else { q.limit };
        let store = self.store();
        let mut hits = Vec::with_capacity(limit.min(ranked.len()));
        for (slot, score, unit) in ranked.into_iter().take(limit) {
            let Some(e) = self.slots[slot as usize].as_ref() else { continue };
            let meta = &e.words.meta;
            let mut u = e.words.units[unit as usize];
            if u.kind == Kind::Title && let Some(other) = self.best_message(e, q, &terms) { u = other; }
            let index = if u.kind == Kind::Title { 0 } else { u.index as usize };
            let unit = (u.kind != Kind::Title).then(|| store.read_events(&e.id, index, index + 1).first().and_then(unit_text)).flatten();
            let (kind, text) = match &unit {
                Some((kind, text)) => (*kind, text.as_str()),
                None => (u.kind, if u.kind == Kind::Title { meta.title.as_str() } else { "" }),
            };
            let (snippet, marks) = snippet_of_terms(text, &terms);
            let around = hits.is_empty().then(|| around_of(&store, &e.id, index, unit.as_ref(), &terms));
            hits.push(Hit { chat: e.id.clone(), title: meta.title.clone(), project: meta.project.clone(), at: u.at, index, snippet, around,
                            kind: kind.name(), archived: meta.archived, helper: meta.helper, marks, score, updated: meta.updated });
        }
        (hits, used_or)
    }

    /// The message with the most of the words, for a chat found by its title.
    fn best_message(&self, e: &Entry, q: &Query, terms: &[String]) -> Option<UnitMeta> {
        let mut score: FxMap<u32, u32> = FxMap::default();
        for &p in terms.iter().flat_map(|t| e.words.places(t)) {
            let u = &e.words.units[(p >> 8) as usize];
            if u.kind != Kind::Title && Self::unit_allowed(u, q) { *score.entry(p >> 8).or_default() += 1; }
        }
        score.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0))).map(|(u, _)| e.words.units[u as usize])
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
            && start + off < first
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
#[cfg(test)]
use std::collections::HashSet;

#[cfg(test)]
pub fn marks_in(s: &str, terms: &HashSet<String>) -> Vec<[usize; 2]> {
    marks_in_pred(s, |t| terms.contains(t))
}

/// The messages before and after a match, with the match itself (`unit`) when it is not the chat's title.
fn around_of(store: &ChatDb, id: &str, index: usize, unit: Option<&(Kind, String)>, terms: &[String]) -> Vec<Value> {
    let item = |i: usize, kind: &str, text: &str, me: bool| {
        let (shown, truncated) = match text.char_indices().nth(AROUND_CHARS) {
            Some((cut, _)) => (&text[..cut], true),
            None => (text, false),
        };
        let mut v = json!({"index": i, "kind": kind, "role": if kind == "user" { "user" } else { "ai" }, "text": shown, "truncated": truncated});
        if me {
            v["match"] = json!(true);
            v["marks"] = json!(marks_in_pred(shown, |t| terms.iter().any(|q| q == t)));
        }
        v
    };
    let near = |later: bool| store.messages_near(id, index, later, AROUND).into_iter().map(|(i, kind, text)| item(i, &kind, &text, false));
    let mut out: Vec<Value> = near(false).collect();
    out.reverse();
    out.extend(unit.map(|(kind, text)| item(index, kind.name(), text, true)));
    out.extend(near(true));
    out
}

// --------------------------------------------------------------------------------------------- the app's index

static INDEX: LazyLock<Mutex<Index>> = LazyLock::new(|| Mutex::new(Index::new(paths::work("chats"), paths::work("chat-index"))));

fn index() -> MutexGuard<'static, Index> { INDEX.lock().unwrap_or_else(|e| e.into_inner()) }

/// Search every saved chat, as they are now.
pub fn search(q: &Query) -> (Vec<Hit>, bool) { let mut ix = index(); ix.refresh(); ix.find(q) }

/// Remove a deleted or moved chat from the search index immediately.
pub fn note_deleted(id: &str) { index().remove(id); }

/// Reindex a restored chat immediately if the index is loaded.
pub fn note_restored(id: &str) { let mut ix = index(); if ix.loaded { ix.reindex(id); } }

/// Read the index on a thread of its own: the page is about to search.
pub fn warm() { std::thread::spawn(|| index().refresh()); }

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
        crate::chat_db::ChatDb::shared().purge_chat(&id);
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
}

