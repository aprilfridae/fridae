//! Explicit skill creation and receipts for existing user-requested changes.
pub mod scan;

use crate::prelude::*;
use crate::{agents::Agent, skill_usage::knowledge};

pub const LEARN_SOURCE: &str = include_str!("../text/learn_source.txt");

pub(crate) fn char_len(s: &str) -> usize { s.chars().count() }

pub(crate) fn cut_end(s: &str, max_chars: usize) -> String {
    if char_len(s) <= max_chars { s.to_string() }
    else if max_chars == 0 { String::new() }
    else { format!("{}…", clamp_chars(&s, max_chars.saturating_sub(1))) }
}

pub(crate) fn read_tail_text(path: &Path, max_bytes: u64) -> Option<(String, bool)> {
    use std::io::{Seek, SeekFrom};
    let mut f = fs::File::open(path).ok()?;
    let from = f.metadata().map(|m| m.len()).unwrap_or(0).saturating_sub(max_bytes);
    f.seek(SeekFrom::Start(from)).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    Some((String::from_utf8_lossy(&buf).into_owned(), from > 0))
}

static SOURCES: LazyLock<Mutex<HashMap<String, f64>>> = LazyLock::new(Default::default);
fn ledger(know: &Path) -> PathBuf { know.join(".fridae-learning").join("ledger.jsonl") }

fn ledger_tail(know: &Path) -> Vec<Value> {
    let Some((text, skipped)) = read_tail_text(&ledger(know), 512 * 1024) else { return Vec::new() };
    text.lines().skip(usize::from(skipped)).filter_map(|l| parse_json(l)).collect()
}

/// Skills created by `chat`'s AI at or after `t`, formatted as chip items.
pub fn skills_made_since(know: &Path, chat: &str, t: f64) -> Vec<Value> {
    let by = format!("ai:{chat}");
    ledger_tail(know).iter()
        .filter(|l| l["by"] == by.as_str() && l["kind"] == "skill" && l["action"] == "create" && l.float("at") >= t)
        .map(|l| {
            let path = l.text("path");
            let name = Path::new(path).parent().and_then(|p| p.file_name()).map(|n| n.shown()).unwrap_or_default();
            json!({"id": l["id"], "kind": "skill_new", "title": name, "summary": format!("New skill: {name}"), "status": "saved", "entry": l["id"], "path": path, "flag": l["flag"]})
        })
        .collect()
}

/// Only read the ledger for an explicit source command. Never inspect the chat transcript.
pub fn finish_source(agent: &Arc<Agent>, completed: bool) {
    let Some(t) = lock(&SOURCES).remove(&agent.id) else { return };
    if !completed { return; }
    let items = skills_made_since(&knowledge(), &agent.id, t);
    agent.put("learned", json!({"review": paths::random_hex(1)[..10].to_string(), "items": items,
        "upto": agent.log_len(), "asked": true, "source": true, "nothing": items.is_empty()}));
}

/// Validate and format a `/learn <folder or URL>` prompt.
pub fn source_message(source: &str) -> Result<String> {
    let s = source.trim();
    if s.is_empty() || s.chars().count() > 2000 || s.contains('\0') {
        bail!("Give a folder or a link after /learn.");
    }
    Ok(LEARN_SOURCE.trim().replace("{source}", s))
}

/// Mark a `/learn <source>` turn start timestamp for `chat`.
pub fn source_started(chat: &str) {
    lock(&SOURCES).insert(chat.to_string(), paths::now_secs() - 1.0);
}

/// Build a `learned_item` status update event.
pub fn item_event(review: &str, item: &str, status: &str, extra: Value) -> Value {
    let mut ev = json!({"review": review, "item": item, "status": status});
    if let (Some(o), Some(e)) = (ev.as_object_mut(), extra.as_object()) {
        o.extend(e.iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.clone(), v.clone())));
    }
    ev
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_nonempty_source_can_create_a_skill() {
        assert!(source_message(&"x".repeat(2001)).is_err());
        assert!(source_message("a\0b").is_err());
        assert!(source_message("  ").is_err());
        let m = source_message("https://example.com/docs").unwrap();
        assert!(m.contains("https://example.com/docs") && m.contains("rbx_skill"));
    }

    #[test]
    fn ordinary_turns_do_not_write_learning_events() {
        let a = crate::agents::new_agent(Some("claude"));
        let before = a.log_len();
        finish_source(&a, true);
        assert_eq!(a.log_len(), before);
        source_started(&a.id);
        finish_source(&a, false);
        finish_source(&a, true);
        assert_eq!(a.log_len(), before);
        crate::agents::remove_agent(&a.id);
    }

    #[test]
    fn item_events_carry_only_what_is_known() {
        let ev = item_event("r1", "i1", "undone", json!({"undo_entry": "5-u", "why": null}));
        assert_eq!(ev, json!({"review": "r1", "item": "i1", "status": "undone", "undo_entry": "5-u"}));
    }
}
