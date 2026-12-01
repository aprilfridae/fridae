//! Search across chats: the chat names and what the user and the AI wrote, in every saved chat (open ones are saved
//! as they go). Words in double quotes are one exact phrase; other words must all be in the same message (or all in
//! the name). Letter case never counts.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
    time::SystemTime,
};

use serde_json::{Value, json};

use crate::paths;

/// The most results one search gives, and the most message results from one chat.
const MOST: usize = 60;
const MOST_PER_CHAT: usize = 3;
/// About how long a result's snippet is, in characters; and the longer passage round it, shown when the result is
/// chosen in the palette (it opens in place to show more of what was said).
const SNIPPET: usize = 160;
const PASSAGE: usize = 420;

/// One saved chat as search reads it: what it is, and each message's text with its whitespace made single spaces
/// (and in lower case, to search in).
struct Doc {
    id: String,
    name: String,
    project: Value,
    ai: String,
    updated: f64,
    lower_name: String,
    /// (index of the event in the chat's events, "user" or "text", the text, the text in lower case)
    msgs: Vec<(usize, &'static str, String, String)>,
}

/// Chats read before, by file, with the file's time and size when read: a file is read again only when it changed.
type Cached = (SystemTime, u64, std::sync::Arc<Doc>);
static CACHE: LazyLock<Mutex<HashMap<PathBuf, Cached>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
/// The most text the cache holds: past it, further chats are read from their files each search instead of kept.
const CACHE_MAX: usize = 256 * 1024 * 1024;

/// About how much memory a read chat takes.
fn doc_bytes(d: &Doc) -> usize {
    d.msgs.iter().map(|m| m.2.len() + m.3.len()).sum::<usize>() + d.name.len() + d.lower_name.len()
}

/// How much the cache holds now (`doc_bytes` of each), changed only under the cache's lock.
static HELD: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Keep a read chat in the cache while the cache has room for it. Call under the cache's lock.
fn keep(cache: &mut HashMap<PathBuf, Cached>, path: PathBuf, entry: Cached) {
    use std::sync::atomic::Ordering::SeqCst;
    if let Some(old) = cache.remove(&path) {
        HELD.fetch_sub(doc_bytes(&old.2), SeqCst);
    }
    let size = doc_bytes(&entry.2);
    if HELD.load(SeqCst) + size <= CACHE_MAX {
        cache.insert(path, entry);
        HELD.fetch_add(size, SeqCst);
    }
}

/// Lower case, one letter for one letter, so a place in the lower-case text is the same place in the text.
fn lower(s: &str) -> String {
    s.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect()
}

fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What a search asks for: the exact phrases and the single words, in lower case.
#[derive(Debug, PartialEq, Default)]
pub struct Query {
    pub phrases: Vec<String>,
    pub words: Vec<String>,
}

impl Query {
    pub fn parse(q: &str) -> Query {
        let mut out = Query::default();
        for (i, part) in q.split('"').enumerate() {
            // the parts between quotes are phrases (an unclosed quote runs to the end)
            if i % 2 == 1 {
                let p = collapse(&lower(part));
                if !p.is_empty() {
                    out.phrases.push(p);
                }
            } else {
                out.words.extend(part.split_whitespace().map(lower));
            }
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.phrases.is_empty() && self.words.is_empty()
    }

    /// Where the first of the query's terms is in `text` (already in lower case), when all of them are in it.
    pub fn first_match(&self, text: &str) -> Option<usize> {
        let mut first: Option<usize> = None;
        for term in self.phrases.iter().chain(&self.words) {
            let at = text.find(term.as_str())?;
            first = Some(first.map_or(at, |f| f.min(at)));
        }
        first
    }
}

/// About `SNIPPET` characters of `text` around byte `at` of its lower-case copy, on one line, with … where cut.
pub fn snippet(text: &str, lower_text: &str, at: usize) -> String {
    around(text, lower_text, at, SNIPPET)
}

/// About `len` characters of `text` around byte `at` of its lower-case copy, with … where cut.
fn around(text: &str, lower_text: &str, at: usize, len: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    let pos = lower_text.get(..at).map(|s| s.chars().count()).unwrap_or(0).min(chars.len());
    let start = pos.saturating_sub(len / 3);
    let end = (start + len).min(chars.len());
    let start = end.saturating_sub(len).min(start);
    let mut s: String = chars[start..end].iter().collect();
    if start > 0 {
        s = format!("…{}", s.trim_start());
    }
    if end < chars.len() {
        s = format!("{}…", s.trim_end());
    }
    s
}

fn read_doc(path: &Path) -> Option<Doc> {
    let d: Value = serde_json::from_str(&fs::read_to_string(path).ok()?).ok()?;
    let stem = path.file_stem()?.to_string_lossy().to_string();
    let name = d["name"].as_str().filter(|s| !s.is_empty()).unwrap_or("Chat").to_string();
    let msgs = d["events"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(n, e)| {
            let role: &'static str = match e["kind"].as_str()? {
                "user" => "user",
                "text" => "text",
                _ => return None,
            };
            let t = collapse(e["text"].as_str()?);
            (!t.is_empty()).then(|| {
                let l = lower(&t);
                (n, role, t, l)
            })
        })
        .collect();
    Some(Doc {
        id: d["id"].as_str().unwrap_or(&stem).to_string(),
        lower_name: lower(&name),
        name,
        project: d["project"].clone(),
        ai: d["ai"].as_str().unwrap_or("claude").to_string(),
        updated: d["updated"].as_f64().unwrap_or(0.0),
        msgs,
    })
}

/// Every saved chat in `dir` (not the deleted or moved ones, which are in folders of their own), from the cache when
/// its file has not changed since it was read.
fn docs(dir: &Path) -> Vec<std::sync::Arc<Doc>> {
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|x| x != "json") {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let (time, len) = (meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), meta.len());
        seen.push(path.clone());
        let cached = CACHE.lock().unwrap().get(&path).filter(|(t, l, _)| *t == time && *l == len).map(|(_, _, d)| d.clone());
        let doc = match cached {
            Some(d) => d,
            None => {
                let Some(d) = read_doc(&path) else { continue };
                let d = std::sync::Arc::new(d);
                keep(&mut CACHE.lock().unwrap_or_else(|e| e.into_inner()), path, (time, len, d.clone()));
                d
            }
        };
        out.push(doc);
    }
    // chats deleted or moved since are no longer kept
    CACHE.lock().unwrap_or_else(|e| e.into_inner()).retain(|p, c| {
        let stays = !p.starts_with(dir) || seen.contains(p);
        if !stays {
            HELD.fetch_sub(doc_bytes(&c.2), std::sync::atomic::Ordering::SeqCst);
        }
        stays
    });
    out
}

/// GET /api/search?q=: the chats whose name or messages match, newest chats first.
pub fn search(q: &str) -> Value {
    search_in(&paths::work("chats"), q)
}

pub fn search_in(dir: &Path, q: &str) -> Value {
    let query = Query::parse(q);
    if query.is_empty() {
        return json!({"results": []});
    }
    let mut all = docs(dir);
    all.sort_by(|a, b| b.updated.total_cmp(&a.updated));
    let mut results = Vec::new();
    for d in all {
        let base = || json!({"id": d.id, "name": d.name, "project": d.project, "ai": d.ai, "updated": d.updated});
        if query.first_match(&d.lower_name).is_some() {
            let mut r = base();
            r["where"] = json!("name");
            r["role"] = Value::Null;
            r["n"] = Value::Null;
            r["snippet"] = json!(d.name);
            results.push(r);
        }
        let hits = d.msgs.iter().filter_map(|(n, role, t, l)| query.first_match(l).map(|at| (*n, *role, snippet(t, l, at), around(t, l, at, PASSAGE))));
        for (n, role, text, more) in hits.take(MOST_PER_CHAT) {
            let mut r = base();
            r["where"] = json!("message");
            r["role"] = json!(role);
            r["n"] = json!(n);
            r["snippet"] = json!(text);
            // more of the message only when there is more than the snippet shows
            r["more"] = if more.chars().count() > text.chars().count() { json!(more) } else { Value::Null };
            results.push(r);
        }
        if results.len() >= MOST {
            break;
        }
    }
    results.truncate(MOST);
    json!({"results": results})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_query_is_phrases_and_words_in_lower_case() {
        let q = Query::parse(r#"  Shop "Buy  Button" UI  "#);
        assert_eq!(q.phrases, vec!["buy button"]);
        assert_eq!(q.words, vec!["shop", "ui"]);
        assert!(Query::parse("   ").is_empty());
        assert!(Query::parse(r#""  ""#).is_empty());
        // an unclosed quote runs to the end
        assert_eq!(Query::parse(r#"a "b c"#).phrases, vec!["b c"]);
        let q = Query::parse(r#"shop "buy button""#);
        assert!(q.first_match(&lower("The SHOP has a Buy Button now")).is_some());
        assert!(q.first_match(&lower("The shop has a buy, button")).is_none(), "a phrase is exact");
        assert!(q.first_match(&lower("buy button only")).is_none(), "every word must be there");
        assert_eq!(Query::parse("b a").first_match("a then b"), Some(0));
    }

    #[test]
    fn a_snippet_is_one_line_around_the_match() {
        let text = format!("{} needle {}", "x".repeat(300), "y".repeat(300));
        let l = lower(&text);
        let s = snippet(&text, &l, l.find("needle").unwrap());
        assert!(s.contains("needle") && s.starts_with('…') && s.ends_with('…'));
        assert!(s.chars().count() <= SNIPPET + 2);
        assert_eq!(snippet("short one", "short one", 6), "short one");
        let long = around(&text, &l, l.find("needle").unwrap(), PASSAGE);
        assert!(long.contains("needle") && long.chars().count() > s.chars().count() && long.chars().count() <= PASSAGE + 2);
    }

    #[test]
    fn a_message_result_has_more_of_the_message_only_when_there_is_more() {
        let dir = paths::test_dir("search-more");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let long = format!("{} the ripples fade {}", "a ".repeat(150), "b ".repeat(150));
        let events = json!([{"kind": "user", "text": "short ripples"}, {"kind": "text", "text": long}]);
        fs::write(dir.join("c.json"), json!({"id": "c", "name": "Lake", "updated": 1.0, "events": events}).to_string()).unwrap();
        let got = search_in(&dir, "ripples");
        let r = got["results"].as_array().unwrap();
        assert!(r[0]["more"].is_null(), "a short message has nothing more");
        let more = r[1]["more"].as_str().unwrap();
        assert!(more.contains("ripples fade") && more.chars().count() > r[1]["snippet"].as_str().unwrap().chars().count());
    }

    #[test]
    fn search_finds_names_and_messages_newest_first() {
        let dir = paths::test_dir("search-chats");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("deleted")).unwrap();
        let chat = |id: &str, name: &str, updated: f64, events: Value| json!({"id": id, "name": name, "project": "/p/game", "ai": "claude", "updated": updated, "events": events});
        fs::write(dir.join("old.json"), chat("old", "Shop work", 10.0, json!([{"kind": "user", "text": "Make the  shop\n UI"}, {"kind": "tool", "label": "shop ui"}, {"kind": "text", "text": "Done: the Shop UI is in."}])).to_string()).unwrap();
        fs::write(dir.join("new.json"), chat("new", "Lobby", 20.0, json!([{"kind": "user", "text": "lobby music"}, {"kind": "text", "text": "Added a shop UI button"}])).to_string()).unwrap();
        let many: Vec<Value> = (0..6).map(|i| json!({"kind": "user", "text": format!("shop ui {i}")})).collect();
        fs::write(dir.join("many.json"), chat("many", "Other", 5.0, json!(many)).to_string()).unwrap();
        fs::write(dir.join("deleted/gone.json"), chat("gone", "Shop UI", 30.0, json!([{"kind": "user", "text": "shop ui"}])).to_string()).unwrap();

        let got = search_in(&dir, "SHOP ui");
        let r = got["results"].as_array().unwrap();
        let ids: Vec<(&str, &str)> = r.iter().map(|x| (x["id"].as_str().unwrap(), x["where"].as_str().unwrap())).collect();
        assert_eq!(ids, vec![("new", "message"), ("old", "message"), ("old", "message"), ("many", "message"), ("many", "message"), ("many", "message")]);
        let first = &r[0];
        assert_eq!((first["role"].as_str(), first["n"].as_u64(), first["ai"].as_str(), first["project"].as_str()), (Some("text"), Some(1), Some("claude"), Some("/p/game")));
        assert_eq!((first["name"].as_str(), first["updated"].as_f64()), (Some("Lobby"), Some(20.0)));
        assert_eq!((r[1]["snippet"].as_str(), r[1]["role"].as_str(), r[1]["n"].as_u64()), (Some("Make the shop UI"), Some("user"), Some(0)), "whitespace collapsed");
        assert_eq!((r[2]["role"].as_str(), r[2]["n"].as_u64()), (Some("text"), Some(2)), "tool events are not searched");
        // the name: all the words in it
        let named = search_in(&dir, "work shop");
        let r = named["results"].as_array().unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!((r[0]["where"].as_str(), r[0]["snippet"].as_str(), r[0]["id"].as_str()), (Some("name"), Some("Shop work"), Some("old")));
        assert!(r[0]["n"].is_null() && r[0]["role"].is_null());
        assert!(search_in(&dir, "  ")["results"].as_array().unwrap().is_empty());
        assert!(search_in(&dir, r#""ui is""#)["results"].as_array().unwrap().len() == 1);

        // a changed file is read again
        fs::write(dir.join("new.json"), chat("new", "Lobby", 21.0, json!([{"kind": "user", "text": "nothing here"}])).to_string()).unwrap();
        let got = search_in(&dir, "lobby");
        assert_eq!(got["results"].as_array().unwrap().iter().map(|x| x["where"].as_str().unwrap()).collect::<Vec<_>>(), vec!["name"]);
    }
}
