//! What the watchers of an AI's own helpers (`agy_helpers`, `claude_helpers`) share: a chat that mirrors one helper,
//! which helpers were shown before, and who is being looked at now.

use crate::prelude::*;
use crate::{
    agents::Agent,
    agy_helpers::{Reading, Shown},
};

/// One helper being shown: its chat (`None` while it is closed, its work done), how far its transcript has been read,
/// whether its last step ended its work, and when it last moved.
pub(crate) struct Mirror {
    pub chat: Option<Arc<Agent>>,
    pub id: String,
    pub read: Reading,
    pub working: bool,
    pub ended: bool,
    pub moved: Instant,
}

impl Mirror {
    pub(crate) fn new(id: String, chat: Option<Arc<Agent>>, read: Reading) -> Self {
        Self { chat, id, read, working: false, ended: false, moved: Instant::now() }
    }

    /// The mirror of a helper met now: one shown by an earlier look is carried on from where that one stopped reading, its
    /// chat open or closed; another gets a chat of its own from `open`, or no mirror.
    pub(crate) fn meet(shown: &ShownBefore, helper: &str, open: impl FnOnce() -> Option<Arc<Agent>>) -> Option<Self> {
        let mirror = match shown.find(helper) {
            Some((id, read)) => {
                let chat = agents::get(&id);
                Self { ended: chat.is_none(), ..Self::new(id, chat, read) }
            }
            None => {
                let chat = open()?;
                Self::new(chat.id.clone(), Some(chat), Reading::default())
            }
        };
        shown.note(helper, &mirror.id, mirror.read);
        Some(mirror)
    }

    /// A closed helper that was given more to do opens again, in the chat `open` finds or makes for it.
    pub(crate) fn reopen(&mut self, shown: &ShownBefore, helper: &str, open: impl FnOnce() -> Option<Arc<Agent>>) {
        if self.chat.is_some() { return; }
        let Some(chat) = open() else { return };
        self.id = chat.id.clone();
        shown.note(helper, &self.id, self.read);
        (self.chat, self.working) = (Some(chat), false);
    }

    /// Shows the helper's new steps and whether it is at work. One that is done loses its chat, which is not kept on
    /// disk. Returns whether anything changed.
    pub(crate) fn show(&mut self, working: bool, new: impl Iterator<Item = Shown>) -> bool {
        let Some(chat) = self.chat.clone() else { return false };
        // at work (again): its turn opens before its new steps show, so they land in it and its row says what it
        // is doing, not the label a turn opens with
        let mut changed = working != self.working;
        if working && !self.working {
            self.working = true;
            chat.mirror_working(true);
        }
        for step in new {
            changed = true;
            match step {
                Shown::Task(t) => chat.mirror_task(&t),
                Shown::Text(t) => chat.mirror_text(&t),
                Shown::Tool(t) => chat.mirror_tool(&t),
            }
        }
        if !working { self.close(); }
        changed
    }

    /// Its work is over: its chat goes. Returns whether it was open.
    pub(crate) fn close(&mut self) -> bool {
        let working = mem::take(&mut self.working);
        let Some(chat) = self.chat.take() else { return false };
        if working { chat.mirror_working(false); }
        agents::purge_helper(&chat.id);
        true
    }
}

/// The helpers shown so far (oldest first): the chat each is shown in and how far its transcript was read, so a later
/// look neither shows one twice nor misses its steps.
pub(crate) struct ShownBefore(Mutex<VecDeque<(String, String, Reading)>>);

impl ShownBefore {
    const MOST: usize = 500;

    pub(crate) const fn new() -> Self { Self(Mutex::new(VecDeque::new())) }

    pub(crate) fn find(&self, helper: &str) -> Option<(String, Reading)> {
        lock(&self.0).iter().find(|(h, _, _)| h == helper).map(|(_, id, r)| (id.clone(), *r))
    }

    pub(crate) fn note(&self, helper: &str, chat: &str, read: Reading) {
        let mut all = lock(&self.0);
        match all.iter_mut().find(|(h, _, _)| h == helper) {
            Some(e) => (e.1, e.2) = (chat.to_string(), read),
            None => {
                all.push_back((helper.to_string(), chat.to_string(), read));
                while all.len() > Self::MOST { all.pop_front(); }
            }
        }
    }
}

/// What is being looked at now, taken off however its look ends, a panic included.
static WATCHED: Mutex<Option<HashSet<String>>> = Mutex::new(None);
struct Watching(String);

impl Drop for Watching {
    fn drop(&mut self) { lock(&WATCHED).get_or_insert_with(HashSet::new).remove(&self.0); }
}

/// Goes over a chat's helpers every `poll`, in a thread of its own, unless `what` is being looked at already. `look`
/// takes the mirrors so far and whether the chat is busy, and says whether anything changed. The look ends when for
/// `quiet_limit` rounds the chat's turn and all its helpers are over and nothing has moved, and at once when the chat is
/// closed or the app is closing.
pub(crate) fn watch(what: String, chat: &Arc<Agent>, poll: Duration, quiet_limit: u32, mut look: impl FnMut(&Arc<Agent>, &mut HashMap<String, Mirror>, bool) -> bool + Send + 'static) {
    if !lock(&WATCHED).get_or_insert_with(HashSet::new).insert(what.clone()) {
        return;
    }
    let chat = chat.clone();
    thread::spawn(move || {
        let _watching = Watching(what);
        let mut mirrors: HashMap<String, Mirror> = HashMap::new();
        let mut quiet = 0u32;
        loop {
            let busy = chat.busy();
            let changed = look(&chat, &mut mirrors, busy);
            let anyone = busy || mirrors.values().any(|m| m.working);
            quiet = if changed || anyone { 0 } else { quiet + 1 };
            if quiet >= quiet_limit || agents::get(&chat.id).is_none() || agents::shutting() {
                break;
            }
            sleep(poll);
        }
        for m in mirrors.values_mut() { m.close(); }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_shown_is_bounded_and_remembers_how_far_it_was_read() {
        let before = ShownBefore::new();
        before.note("conv-keep", "c-keep", Reading { at: 42, skipping: false });
        assert_eq!(before.find("conv-keep"), Some(("c-keep".to_string(), Reading { at: 42, skipping: false })), "a later look carries on from there");
        for n in 0..(ShownBefore::MOST + 10) {
            before.note(&format!("conv-fill-{n}"), "c-x", Reading::default());
        }
        assert!(before.0.lock().unwrap().len() <= ShownBefore::MOST);
        assert_eq!(before.find("conv-keep"), None, "the oldest went first");
    }

    #[test]
    fn a_look_is_let_go_of_even_when_it_panics() {
        let what = "/nowhere/brain/panicking".to_string();
        lock(&WATCHED).get_or_insert_with(HashSet::new).insert(what.clone());
        let w = what.clone();
        let _ = thread::spawn(move || {
            let _w = Watching(w);
            panic!("a look that fails");
        })
        .join();
        assert!(!lock(&WATCHED).as_ref().unwrap().contains(&what));
    }
}
