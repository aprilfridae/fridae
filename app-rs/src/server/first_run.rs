//! The first run: whether the page shows its three-step welcome card (ui/src/chat/StartCard.tsx) in place of the plain
//! empty start. It is decided once, the first time the app can tell: a brand-new install (no AI signed in, no project
//! and no chat) gets the card, and any other install never does. The answer is kept in the settings file
//! (`first_run`: "open" while the card shows, "done" once it is finished or skipped), so the card goes away for good.
use std::{
    fs,
    sync::atomic::{AtomicBool, Ordering},
};

use serde_json::{Value, json};

use crate::{agents, opencode, paths, projects};

const KEY: &str = "first_run";
static DONE: AtomicBool = AtomicBool::new(false);

/// How many real chats already exist on this install: persisted chat logs plus any live chat that has messages.
/// The empty bootstrap slot created at startup does not count as an existing chat.
fn existing_chats() -> usize {
    let saved = fs::read_dir(paths::work("chats"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .count();
    let live = agents::agents().iter().filter(|a| a.has_messages()).count();
    saved + live
}

/// Whether the welcome card shows now (the page's status, `first_run`).
pub fn open() -> bool {
    if !cfg!(test) && DONE.load(Ordering::Relaxed) {
        return false;
    }
    match paths::load_config().get(KEY).and_then(Value::as_str) {
        // a project made or opened anywhere (the card, the sidebar's New project) ends the card too
        Some("open") if !projects::saved_paths().is_empty() => {
            finish();
            false
        }
        Some("done") => {
            DONE.store(true, Ordering::Relaxed);
            false
        }
        Some(kept) => kept == "open",
        None => {
            let installed: Vec<&str> = paths::AIS.iter().copied().chain(["chatgpt"]).filter(|a| paths::find_ai(a).is_some()).collect();
            let seen = Seen { sign_in: crate::signin::state(), installed, opencode_in: !opencode::signed_in().is_empty(), projects: projects::saved_paths().len(), chats: existing_chats() };
            // not known yet (a sign-in still being asked about): no card for now, and asked again with the next status
            let Some(new) = brand_new(&seen) else { return false };
            let is_open = paths::update_config(|cfg| cfg.entry(KEY).or_insert(json!(if new { "open" } else { "done" })).as_str() == Some("open"));
            if !is_open {
                DONE.store(true, Ordering::Relaxed);
            }
            is_open
        }
    }
}

fn finish_in(cfg: &mut serde_json::Map<String, Value>) {
    cfg.insert(KEY.into(), json!("done"));
    cfg.entry(paths::AUTONOMOUS_AGENTS_KEY).or_insert(json!(false));
}

/// POST /api/first-run: the card was finished or skipped (or a project was made). It never shows again.
pub fn finish() -> Value {
    DONE.store(true, Ordering::Relaxed);
    paths::update_config(finish_in);
    json!({"ok": true})
}

/// What the app sees of this install when it decides.
struct Seen {
    /// each sign-in as `signin::state` has it (the AIs' own and added accounts', "claude:work")
    sign_in: Value,
    /// the AIs whose program is on this computer
    installed: Vec<&'static str>,
    /// Fridae's own OpenCode sign-in has an account
    opencode_in: bool,
    projects: usize,
    chats: usize,
}

/// A brand-new install: no project, no chat, no added account and no AI signed in. None while a sign-in of an
/// installed AI has not been read yet. Where no sign-in is offered (Windows), the projects and chats decide.
fn brand_new(s: &Seen) -> Option<bool> {
    if s.projects > 0 || s.chats > 0 || s.opencode_in {
        return Some(false);
    }
    let mut known = true;
    for (id, v) in s.sign_in.as_object().into_iter().flatten() {
        // an added account means the user has been here before
        if id.contains(':') {
            return Some(false);
        }
        if v["offered"] != true || !s.installed.contains(&id.as_str()) {
            continue;
        }
        match v["state"].as_str() {
            Some("in") => return Some(false),
            Some("out") => {}
            _ if v["checked"] != true => known = false,
            _ => {}
        }
    }
    known.then_some(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(sign_in: Value, installed: &[&'static str]) -> Seen {
        Seen { sign_in, installed: installed.to_vec(), opencode_in: false, projects: 0, chats: 0 }
    }

    #[test]
    fn only_a_brand_new_install_gets_the_card() {
        // nothing installed, nothing signed in: brand new
        let nothing = json!({"claude": {"offered": true, "state": "unknown", "checked": false}, "gemini": {"offered": true, "state": "unknown"}});
        assert_eq!(brand_new(&seen(nothing.clone(), &[])), Some(true));
        // installed and signed out: still brand new
        let out = json!({"claude": {"offered": true, "state": "out", "checked": true}});
        assert_eq!(brand_new(&seen(out.clone(), &["claude"])), Some(true));
        // installed, but its sign-in not read yet: wait
        assert_eq!(brand_new(&seen(nothing, &["claude"])), None);
        // read, and the tool would not say: counted as not signed in
        assert_eq!(brand_new(&seen(json!({"claude": {"offered": true, "state": "unknown", "checked": true}}), &["claude"])), Some(true));
        // one AI signed in, an added account, a project, a chat or Fridae's OpenCode account: not new
        assert_eq!(brand_new(&seen(json!({"claude": {"offered": true, "state": "out"}, "gemini": {"offered": true, "state": "in"}}), &["claude", "gemini"])), Some(false));
        assert_eq!(brand_new(&seen(json!({"claude:work": {"offered": true, "state": "out"}}), &["claude"])), Some(false));
        assert_eq!(brand_new(&Seen { projects: 1, ..seen(out.clone(), &["claude"]) }), Some(false));
        assert_eq!(brand_new(&Seen { chats: 2, ..seen(out.clone(), &["claude"]) }), Some(false));
        assert_eq!(brand_new(&Seen { opencode_in: true, ..seen(out, &["claude"]) }), Some(false));
        // Windows offers no sign-in: no project and no chat is enough
        assert_eq!(brand_new(&seen(json!({"claude": {"offered": false, "state": "unknown"}}), &["claude"])), Some(true));
    }

    #[test]
    fn finish_defaults_unset_autonomous_agents_to_false_and_preserves_true() {
        let mut skipped = serde_json::Map::new();
        skipped.insert(KEY.into(), json!("open"));
        finish_in(&mut skipped);
        assert_eq!(skipped.get(KEY).and_then(Value::as_str), Some("done"));
        assert_eq!(skipped.get(paths::AUTONOMOUS_AGENTS_KEY).and_then(Value::as_bool), Some(false));

        let mut opted_in = serde_json::Map::new();
        opted_in.insert(KEY.into(), json!("open"));
        opted_in.insert(paths::AUTONOMOUS_AGENTS_KEY.into(), json!(true));
        finish_in(&mut opted_in);
        assert_eq!(opted_in.get(KEY).and_then(Value::as_str), Some("done"));
        assert_eq!(opted_in.get(paths::AUTONOMOUS_AGENTS_KEY).and_then(Value::as_bool), Some(true));
    }
}
