//! Case-insensitive full-text search across saved chats (quoted exact phrases + unquoted AND words),
//! backed by `chat_db`'s embedded SQLite FTS5 index.

use std::path::Path;

use serde_json::{Value, json};

use crate::{chat_db::ChatDb, paths};

const MOST: usize = 60;
const MOST_PER_CHAT: usize = 3;
const SNIPPET: usize = 160;
const PASSAGE: usize = 420;

fn lower(s: &str) -> String { s.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect() }
fn collapse(s: &str) -> String { s.split_whitespace().collect::<Vec<_>>().join(" ") }

/// Parsed search query: lowercase exact phrases and single words.
#[derive(Debug, PartialEq, Default)]
pub struct Query { pub phrases: Vec<String>, pub words: Vec<String> }

impl Query {
    pub fn parse(q: &str) -> Query {
        let mut out = Query::default();
        for (i, part) in q.split('"').enumerate() {
            if i % 2 == 1 {
                let p = collapse(&lower(part));
                if !p.is_empty() { out.phrases.push(p); }
            } else {
                out.words.extend(part.split_whitespace().map(lower));
            }
        }
        out
    }

    pub fn is_empty(&self) -> bool { self.phrases.is_empty() && self.words.is_empty() }

    /// Earliest byte offset in `text` (lowercased) when every phrase and word matches.
    pub fn first_match(&self, text: &str) -> Option<usize> {
        let mut first: Option<usize> = None;
        for term in self.phrases.iter().chain(&self.words) {
            let at = text.find(term.as_str())?;
            first = Some(first.map_or(at, |f| f.min(at)));
        }
        first
    }
}

/// Extract a ~`SNIPPET`-char excerpt around byte `at` of `lower_text`, adding `…` where truncated.
pub fn snippet(text: &str, lower_text: &str, at: usize) -> String { around(text, lower_text, at, SNIPPET) }

fn around(text: &str, lower_text: &str, at: usize, len: usize) -> String {
    let total = text.chars().count();
    let pos = lower_text.get(..at).map(|s| s.chars().count()).unwrap_or(0).min(total);
    let end = (pos.saturating_sub(len / 3) + len).min(total);
    let start = end.saturating_sub(len).min(pos.saturating_sub(len / 3));
    let (mut start_byte, mut end_byte) = (text.len(), text.len());
    for (idx, (b, _)) in text.char_indices().enumerate() {
        if idx == start { start_byte = b; }
        if idx == end { end_byte = b; break; }
    }
    let slice = &text[start_byte..end_byte];
    let mut s = if start > 0 { format!("…{}", slice.trim_start()) } else { slice.to_string() };
    if end < total { s = format!("{}…", s.trim_end()); }
    s
}

/// `GET /api/search?q=`: search saved chats in `work/chats`, newest first.
pub fn search(q: &str) -> Value { search_in(&paths::work("chats"), q) }

pub fn search_in(dir: &Path, q: &str) -> Value {
    let query = Query::parse(q);
    if query.is_empty() { return json!({"results": []}); }
    let candidates = ChatDb::for_dir(dir).search_messages_newest_first(&query.phrases, &query.words, MOST);
    let mut results = Vec::new();
    for (rec, msgs) in candidates {
        let name = if rec.name.is_empty() { "Chat" } else { rec.name.as_str() };
        let lower_name = lower(name);
        let project = rec.project.as_deref().map(|p| json!(p)).unwrap_or(Value::Null);
        let ai = if rec.ai.is_empty() { "claude" } else { rec.ai.as_str() };
        if query.first_match(&lower_name).is_some() {
            results.push(json!({"id": rec.id, "name": name, "project": project, "ai": ai, "updated": rec.updated, "where": "name", "role": null, "n": null, "snippet": name}));
        }
        let hits = msgs.into_iter().filter_map(|(n, role, raw)| {
            let t = collapse(&raw);
            if t.is_empty() { return None; }
            let l = lower(&t);
            let at = query.first_match(&l)?;
            Some((n, role, snippet(&t, &l, at), around(&t, &l, at, PASSAGE)))
        });
        for (n, role, text, more) in hits.take(MOST_PER_CHAT) {
            let more_val = if more.chars().count() > text.chars().count() { json!(more) } else { Value::Null };
            results.push(json!({"id": rec.id, "name": name, "project": project, "ai": ai, "updated": rec.updated, "where": "message", "role": role, "n": n, "snippet": text, "more": more_val}));
        }
        if results.len() >= MOST { break; }
    }
    results.truncate(MOST);
    json!({"results": results})
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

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

    #[test]
    fn search_finds_old_chats_beyond_first_200_files() {
        let dir = paths::test_dir("search-many-old");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let oldest = json!({"id": "oldest", "name": "Ancient Needle", "updated": 1.0, "events": [{"kind": "user", "text": "rareneedle"}]});
        fs::write(dir.join("oldest.json"), oldest.to_string()).unwrap();
        // Create 215 newer chats, some matching a different term or the same term, so idx >= 200 would skip oldest if cut off.
        for i in 0..215 {
            let c = json!({"id": format!("c-{i}"), "name": format!("Chat {i}"), "updated": 100.0 + i as f64, "events": [{"kind": "user", "text": "rareneedle"}]});
            fs::write(dir.join(format!("c-{i}.json")), c.to_string()).unwrap();
        }
        let unique = search_in(&dir, "Ancient Needle");
        let r = unique["results"].as_array().unwrap();
        assert_eq!(r.len(), 1, "older chat >200 files back must still be found");
        assert_eq!(r[0]["id"], "oldest");
        let _ = fs::remove_dir_all(&dir);
    }
}
