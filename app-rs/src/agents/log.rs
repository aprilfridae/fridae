//! A chat's events in memory. A chat opened from disk keeps only its latest turns here; what came before is read when
//! something needs the whole of it (the text handed to another AI, an export, going back to an earlier message).

use std::{
    collections::BTreeSet,
    ops::{Deref, DerefMut, Range},
};

use crate::prelude::*;
use crate::chat_db::ChatDb;
use super::{
    history_window::{PAGE, STATE, boundary, compact},
    is_user,
};

/// The part of a log that is only on disk.
struct Older {
    chat: String,
    len: usize,
    /// Where the user's messages are (without their words) and the events that say how the chat stands, each with its
    /// place in the log: enough to page through the chat and to save it (`chat_db::MARKS`).
    marks: Vec<(usize, Value)>,
}

#[derive(Default)]
pub(super) struct Log {
    older: Option<Older>,
    kept: Vec<Value>,
    /// The whole log, once a shared borrow asked for it. It takes the place of `kept` at the next change.
    whole: OnceLock<Vec<Value>>,
    /// How many of the events are the user's messages; `None` after a change that may have altered it.
    users: Option<usize>,
    /// The chat's file holds the first `saved` events as they are here, but for those in `edited`.
    saved: usize,
    edited: BTreeSet<usize>,
    epoch: u64,
}

/// What a save has to write, and the state of the log it was taken from.
pub(super) struct Unsaved {
    pub from: usize,
    pub tail: Vec<Value>,
    pub edits: Vec<(usize, Value)>,
    epoch: u64,
}

impl From<Vec<Value>> for Log {
    fn from(kept: Vec<Value>) -> Log { Log { kept, ..Log::default() } }
}

impl Deref for Log {
    type Target = Vec<Value>;
    fn deref(&self) -> &Vec<Value> {
        if self.older.is_none() { &self.kept } else { self.whole.get_or_init(|| self.range(0..self.len())) }
    }
}

impl DerefMut for Log {
    /// Anything may be changed through this, so the next save writes every event again.
    fn deref_mut(&mut self) -> &mut Vec<Value> {
        self.load();
        (self.users, self.saved) = (None, 0);
        self.edited.clear();
        self.epoch += 1;
        &mut self.kept
    }
}

impl PartialEq<Vec<Value>> for Log {
    fn eq(&self, other: &Vec<Value>) -> bool { **self == *other }
}

impl serde::Serialize for Log {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> { (**self).serialize(s) }
}

impl std::fmt::Debug for Log {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { (**self).fmt(f) }
}

impl Log {
    /// The log of a saved chat of `len` events, given its `marks`: its latest page is read, the rest stays on disk.
    pub fn open(chat: &str, len: usize, marks: Vec<(usize, Value)>) -> Log {
        let mut log = Log { older: Some(Older { chat: chat.to_string(), len, marks }), saved: len, ..Log::default() };
        let start = log.page_start(len);
        log.kept = log.range(start..len);
        if let Some(o) = &mut log.older {
            o.len = start;
            o.marks.retain(|(at, _)| *at < start);
        }
        log.older.take_if(|_| start == 0);
        log.users = Some(log.users_before(len));
        log
    }

    fn first(&self) -> usize { self.older.as_ref().map_or(0, |o| o.len) }
    fn marks(&self) -> &[(usize, Value)] { self.older.as_ref().map_or(&[], |o| &o.marks) }

    /// Bring what is only on disk into memory.
    fn load(&mut self) {
        if self.older.is_some() {
            self.kept = self.whole.take().unwrap_or_else(|| self.range(0..self.len()));
            self.older = None;
        }
    }

    /// The whole log in memory, without what the chat's file no longer has, and all of it to be written again.
    pub fn rescue(&mut self) { self.deref_mut().retain(|e| !e.is_null()); }

    pub fn len(&self) -> usize { self.first() + self.kept.len() }
    pub fn is_empty(&self) -> bool { self.len() == 0 }
    pub fn last(&self) -> Option<&Value> { self.kept.last() }
    pub fn user_count(&self) -> usize { self.users.unwrap_or_else(|| self.users_before(self.len())) }

    fn users_before(&self, end: usize) -> usize {
        self.marks().iter().filter(|(at, e)| *at < end && is_user(e)).count()
            + self.kept.iter().take(end.saturating_sub(self.first())).filter(|e| is_user(e)).count()
    }

    /// Copies of the events in `range`, read from disk where they are only there.
    pub fn range(&self, range: Range<usize>) -> Vec<Value> {
        let first = self.first();
        let mut out = Vec::with_capacity(range.len());
        if let Some(o) = self.older.as_ref().filter(|_| range.start < first) {
            let end = range.end.min(first);
            // (a read that failed is tried again: what is missing here would be missing from what the AI is told)
            for tries in 0..4 {
                if tries > 0 { sleep(millis(50 << tries)); }
                if let Ok(read) = ChatDb::shared().read_events(&o.chat, range.start, end) { out = read; break; }
            }
            out.resize(end - range.start, Value::Null);
            for &at in self.edited.range(range.start..end) {
                out[at - range.start] = self.peek(at).cloned().unwrap_or_default();
            }
        }
        out.extend_from_slice(&self.kept[range.start.saturating_sub(first)..range.end.saturating_sub(first)]);
        out
    }

    /// The event at `at`: of those only on disk, a mark or nothing.
    fn peek(&self, at: usize) -> Option<&Value> {
        match at.checked_sub(self.first()) {
            Some(i) => self.kept.get(i),
            None => self.marks().binary_search_by_key(&at, |(n, _)| *n).ok().map(|i| &self.marks()[i].1),
        }
    }

    /// The marks and the events in memory, oldest first, with their places.
    fn known(&self) -> impl DoubleEndedIterator<Item = (usize, &Value)> {
        let first = self.first();
        self.marks().iter().map(|(at, e)| (*at, e)).chain(self.kept.iter().enumerate().map(move |(i, e)| (first + i, e)))
    }
    pub fn signs(&self) -> impl DoubleEndedIterator<Item = &Value> { self.known().map(|(_, e)| e) }

    /// The latest event of a kind that is always at hand (`chat_db::MARKS`), and its place.
    pub fn latest(&self, kind: &str, wanted: impl Fn(&Value) -> bool) -> Option<usize> {
        self.known().rev().find(|(_, e)| e["kind"] == kind && wanted(e)).map(|(at, _)| at)
    }

    /// Where the user's latest message is; the end when there is none.
    pub fn last_user(&self) -> usize { self.latest("user", |_| true).unwrap_or(self.len()) }

    /// Where the message is that a turn was begun with: the latest that was not put into a running one.
    pub fn sent_again(&self) -> usize { self.latest("user", |e| e["steered"] != true).unwrap_or(self.len()) }

    /// What came after the user's latest message.
    pub fn last_turn(&self) -> &[Value] { &self.kept[self.kept.iter().rposition(is_user).map_or(0, |i| i + 1)..] }

    pub fn push(&mut self, e: Value) {
        if self.whole.get().is_some() { self.load(); }
        self.users = Some(self.user_count() + usize::from(is_user(&e)));
        self.kept.push(e);
    }

    /// Put another event in the place of one `latest` found.
    pub fn replace(&mut self, at: usize, e: Value) {
        if self.whole.get().is_some() { self.load(); }
        let first = self.first();
        let place = match (at.checked_sub(first), &mut self.older) {
            (Some(i), _) => self.kept.get_mut(i),
            (None, Some(o)) => o.marks.binary_search_by_key(&at, |(n, _)| *n).ok().map(|i| &mut o.marks[i].1),
            (None, None) => None,
        };
        let Some(place) = place else { return };
        *place = e;
        if at < self.saved { self.edited.insert(at); }
        self.epoch += 1;
    }

    pub fn truncate(&mut self, len: usize) {
        self.load();
        self.kept.truncate(len);
        self.users = None;
        self.saved = self.saved.min(len);
        self.edited.retain(|at| *at < len);
        self.epoch += 1;
    }

    /// Compactions a closed chat left running read as stopped.
    pub fn stop_open_rows(&mut self) {
        let open: Vec<(usize, Value)> = self.known().filter(|(_, e)| e["kind"] == "compact" && e["state"] == "running").map(|(at, e)| (at, e.clone())).collect();
        for (at, mut e) in open {
            e["state"] = json!("stopped");
            self.replace(at, e);
        }
    }

    /// Where the page that ends at `end` starts: at a real turn, not inside a reply. A very large turn is kept whole.
    fn page_start(&self, end: usize) -> usize {
        let edge = end.saturating_sub(PAGE);
        let turn = |at: &usize| self.peek(*at).is_some_and(boundary);
        if edge == 0 { 0 } else { (edge..end).find(turn).or_else(|| (0..edge).rev().find(turn)).unwrap_or(0) }
    }

    /// The latest turns before `end`, as a page shows them. What came before them is one `history_before` event and
    /// the chat's state there; its places are those of the whole log.
    pub fn page(&self, end: usize) -> Vec<Value> {
        let start = self.page_start(end);
        let mut out = Vec::new();
        if start > 0 {
            out.push(json!({"kind": "history_before", "before": start, "users": self.users_before(start)}));
            let mut state: Vec<&Value> = Vec::new();
            for (_, e) in self.known().rev().skip_while(|(at, _)| *at >= start) {
                if STATE.iter().any(|kind| e["kind"] == *kind) && !state.iter().any(|s| s["kind"] == e["kind"]) { state.push(e); }
                if state.len() == STATE.len() { break; }
            }
            out.extend(state.into_iter().rev().map(|e| {
                let mut e = e.clone();
                if e["kind"] == "account" { e["picked"] = json!(false); }
                if e["kind"] == "model" { e["reported"] = json!(false); }
                e
            }));
        }
        out.extend(match start.checked_sub(self.first()) {
            Some(from) => compact(&self.kept[from..end - self.first()]),
            None => compact(&self.range(start..end)),
        });
        out
    }

    /// The page before `end`, which a page the user has open names with the number of messages before it. `None` when
    /// the chat has since been rewound or cleared.
    pub fn page_before(&self, end: usize, users: usize) -> Option<Vec<Value>> {
        (end > 0 && self.peek(end).is_some_and(boundary) && self.users_before(end) == users).then(|| self.page(end))
    }

    pub fn unsaved(&self) -> Unsaved {
        let from = self.saved.min(self.len());
        let edits = self.edited.iter().filter_map(|&at| Some((at, self.peek(at)?.clone()))).collect();
        Unsaved { from, tail: self.range(from..self.len()), edits, epoch: self.epoch }
    }

    /// `done` is in the chat's file: the next save starts after it, unless something it holds was changed meanwhile.
    pub fn mark_saved(&mut self, done: &Unsaved) {
        if self.epoch == done.epoch {
            self.saved = (done.from + done.tail.len()).min(self.len());
            self.edited.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat_db::ChatRecord;

    /// A long chat with every kind of event a page or a save treats in its own way.
    fn long_chat() -> Vec<Value> {
        let mut log = vec![json!({"kind": "context", "used": 1}), json!({"kind": "ai", "ai": "gemini"})];
        for turn in 0..300 {
            log.push(json!({"kind": "user", "text": format!("message {turn}"), "auto": turn % 7 == 3, "steered": turn % 11 == 5}));
            log.push(json!({"kind": "model", "name": format!("m{}", turn % 4), "reported": true}));
            if turn % 40 == 9 { log.push(json!({"kind": "account", "account": 2, "picked": true})); }
            if turn == 20 { log.push(json!({"kind": "question", "card": "q1", "state": "open"})); }
            if turn == 30 { log.push(json!({"kind": "compact", "cid": "k1", "state": "running"})); }
            log.extend((0..turn % 9).map(|n| json!({"kind": "tool", "label": format!("step {n}"), "call": format!("{turn}-{n}")})));
            log.push(json!({"kind": "text", "text": "reply"}));
            log.push(json!({"kind": "changes", "turn": turn, "files": ["a", "b"]}));
            log.push(json!({"kind": "done"}));
        }
        log
    }

    fn saved(id: &str, log: &[Value]) -> ChatRecord {
        let rec = ChatRecord::from_json(id, "active", &json!({"id": id, "name": "Long"}));
        ChatDb::shared().save_chat(&rec, log, 0).unwrap();
        rec
    }
    fn opened(id: &str) -> Log {
        let (_, len, marks) = ChatDb::shared().read_outline(id).unwrap();
        Log::open(id, len, marks)
    }

    #[test]
    fn a_partly_loaded_log_reads_pages_and_counts_as_the_whole_one() {
        let (id, all) = (format!("c-part-{}", crate::paths::random_hex(4)), long_chat());
        saved(&id, &all);
        let (part, whole) = (opened(&id), Log::from(all.clone()));
        assert!(part.kept.len() < 400 && part.older.is_some(), "only its latest turns are in memory");
        assert_eq!((part.len(), part.user_count(), part.last_user()), (all.len(), whole.user_count(), whole.last_user()));
        assert_eq!((part.last(), part.last_turn()), (all.last(), whole.last_turn()));
        assert_eq!(crate::turns::next_turn(part.signs()), 300);
        let (mut page, mut pages) = (part.page(part.len()), 0);
        assert_eq!(page, whole.page(all.len()));
        while page[0]["kind"] == "history_before" {
            let (end, users) = (page[0]["before"].as_u64().unwrap() as usize, page[0]["users"].as_u64().unwrap() as usize);
            assert!(part.page_before(end, users + 1).is_none() && part.page_before(end + 1, users).is_none());
            page = part.page_before(end, users).unwrap();
            assert_eq!(page, whole.page_before(end, users).unwrap(), "the page before {end}");
            pages += 1;
        }
        assert!(pages > 3 && part.whole.get().is_none(), "paging never brings the whole chat into memory");
        assert_eq!(part.range(3..900), all[3..900]);
        assert_eq!(part, all, "and all of it is there when it is asked for");
        ChatDb::shared().purge_chat(&id);
    }

    #[test]
    fn a_partly_loaded_log_saves_only_what_changed() {
        let (id, mut all) = (format!("c-save-{}", crate::paths::random_hex(4)), long_chat());
        let rec = saved(&id, &all);
        let mut log = opened(&id);
        log.stop_open_rows();
        let compact = all.iter().position(|e| e["kind"] == "compact").unwrap();
        all[compact]["state"] = json!("stopped");
        let question = log.latest("question", |e| e["card"] == "q1").unwrap();
        log.replace(question, json!({"kind": "question", "card": "q1", "state": "answered"}));
        all[question]["state"] = json!("answered");
        log.replace(log.latest("context", |_| true).unwrap(), json!({"kind": "context", "used": 2}));
        all[0]["used"] = json!(2);
        for e in [json!({"kind": "user", "text": "one more"}), json!({"kind": "done"})] {
            log.push(e.clone());
            all.push(e);
        }
        let unsaved = log.unsaved();
        assert_eq!((unsaved.tail.len(), unsaved.edits.len(), log.older.is_some()), (2, 3, true));
        assert!(ChatDb::shared().save_changes(&rec, &unsaved.tail, unsaved.from, &unsaved.edits).unwrap());
        log.replace(question, json!({"kind": "question", "card": "q1", "state": "skipped"}));
        log.mark_saved(&unsaved);
        assert_eq!(log.unsaved().edits.len(), 3, "a change made during a save is written by the next one");
        assert_eq!(opened(&id), all, "the chat's file has every change");
        all[question]["state"] = json!("skipped");
        assert_eq!(log, all, "what is not saved yet is not lost when the rest is read");
        // going back to an earlier message
        log.truncate(700);
        assert_eq!((log.len(), log.user_count(), log.unsaved().from), (700, all[..700].iter().filter(|e| is_user(e)).count(), 700));
        ChatDb::shared().purge_chat(&id);
    }
}
