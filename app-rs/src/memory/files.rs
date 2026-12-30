//! House rules and About you are kept twice: in the store, which the AIs' instructions and Settings read, and as Markdown files,
//! which the AIs' own tool (`rbx_vault`) and the learning reviewer write. A rule that was only in its file never reached a chat.
//! What either side changed since the two last agreed is brought to the other, line by line, so nothing that was taught is lost
//! and what was taken away stays away.

use super::*;

/// What both sides last held, by id.
const AGREED: &str = "agreed.json";
pub const ABOUT: &str = "about/you";
pub const RULES: &str = "rule/global";

/// One text that has a file.
pub struct Kept { pub id: String, pub kind: MemoryKind, pub title: String, pub project: Option<String>, pub file: PathBuf }

impl Kept {
    pub fn about(home: &Path) -> Kept { Kept { id: ABOUT.into(), kind: MemoryKind::About, title: "About you".into(), project: None, file: crate::notes::all_dir(home).join("About you.md") } }
    pub fn rules(home: &Path) -> Kept { Kept { id: RULES.into(), kind: MemoryKind::Rule, title: "House rules".into(), project: None, file: crate::notes::all_dir(home).join("House rules.md") } }
    pub fn rules_of(home: &Path, project: &str) -> Kept {
        Kept { id: project_rule_id(project), kind: MemoryKind::Rule, title: format!("{} House rules", projects::name_of(project)), project: Some(project.into()), file: projects::notes_dir(home, project).join("House rules.md") }
    }
    fn heading(&self) -> &'static str { if self.kind == MemoryKind::Rule { "# House rules\n\n" } else { "" } }
}

/// The lines that say something: no blank ones, and not the file's heading.
fn lines(t: &str) -> Vec<&str> { t.lines().map(str::trim_end).filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with("# ")).collect() }

/// Both sides' changes to `base`. Without one that they agreed on, all lines of both.
fn merged(base: &str, stored: &str, file: &str) -> Vec<String> {
    let (base, stored, file) = (lines(base), lines(stored), lines(file));
    let gone = |l: &&str, from: &[&str]| base.contains(l) && !from.contains(l);
    // (the side that changed keeps its own order)
    let (first, second) = if stored == base { (&file, &stored) } else { (&stored, &file) };
    let mut out: Vec<String> = Vec::new();
    for l in first.iter().filter(|l| !gone(l, second)).chain(second.iter().filter(|l| !gone(l, first))) {
        if !out.iter().any(|o| o == l) { out.push((*l).to_string()); }
    }
    out
}

fn agreed(dir: &Path) -> Object { fs::read_to_string(dir.join(AGREED)).ok().and_then(|t| parse_json(&t)).and_then(|v| v.as_object().cloned()).unwrap_or_default() }

/// Brings the two together. `dir`: where it is noted what they agreed on, for each store (`whose`, "" for this computer's own) by
/// itself: what one of them has not heard of yet is not what it took away. `stored`: the text that the store has, asked for once
/// it is this one's turn, or an old copy would make a new rule look like one that was taken away. `put` stores a text ("" takes it
/// away) and says whether it could. True when anything changed.
pub fn agree(dir: &Path, whose: &str, stored: impl FnOnce() -> String, k: &Kept, put: impl FnOnce(&Kept, &str, &str) -> bool) -> bool {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = lock(&ONE);
    // (never through a link, and a file that cannot be read says nothing)
    let there = fs::symlink_metadata(&k.file);
    let on_disk = match &there {
        Ok(m) if m.file_type().is_file() => match fs::read_to_string(&k.file) { Ok(t) => Some(t), Err(_) => return false },
        Ok(_) => return false,
        Err(_) => None,
    };
    let mut known = agreed(dir);
    let id = if whose.is_empty() { k.id.clone() } else { format!("{}@{whose}", k.id) };
    let stored = stored();
    let base = known.get(&id).and_then(Value::as_str).unwrap_or("").to_string();
    // A file that is not there (another computer's folder, a project on a disk that is not connected) took nothing away.
    let Some(file) = on_disk else { return false };
    let now = merged(&base, &stored, &file);
    let text = now.join("\n");
    let (same_store, same_file) = (lines(&stored) == now, lines(&file) == now);
    if !same_store && !put(k, &text, &stored) { return false; }
    if !same_file {
        // (one of the AIs may have written in the meantime: then this is looked at again the next time)
        if fs::read_to_string(&k.file).ok().as_deref() != Some(file.as_str()) { return !same_store; }
        let whole = if text.is_empty() { k.heading().to_string() } else { format!("{}{text}\n", k.heading()) };
        if paths::write_atomic_file(&k.file, whole.as_bytes(), false).is_err() { return !same_store; }
    }
    if lines(&base) != now {
        known.insert(id, json!(text));
        let _ = fs::create_dir_all(dir);
        let _ = rc::write_private(&dir.join(AGREED), Value::Object(known).to_string().as_bytes());
    }
    !same_store || !same_file
}

/// With this computer's own store.
fn agree_here(store: &MemoryStore, k: &Kept) -> bool { agree(store.dir(), "", || text_in(store, k), k, here(store)) }
fn text_in(store: &MemoryStore, k: &Kept) -> String { store.get(&k.id).map(|e| e.content).unwrap_or_default() }
fn here(store: &MemoryStore) -> impl Fn(&Kept, &str, &str) -> bool + '_ {
    // (saved in Settings just now: that is looked at first, the next time)
    |k, text, was| if text_in(store, k) != was { false } else if text.is_empty() { store.delete(&k.id).is_ok() } else { store.upsert(&k.id, k.kind, &k.title, text, k.project.as_deref(), vec![if k.kind == MemoryKind::Rule { "rules" } else { "profile" }.into()], "user").is_ok() }
}

/// Before one is read for a chat: looks only when the file or the store is another than at the last look.
pub fn look(store: &MemoryStore, k: &Kept) {
    type Stamp = (Option<SystemTime>, u64, u64);
    static SEEN: Mutex<Option<HashMap<PathBuf, Stamp>>> = Mutex::new(None);
    let stamp = || -> Stamp { let m = fs::metadata(&k.file).ok(); (m.as_ref().and_then(|m| m.modified().ok()), m.map_or(0, |m| m.len()), store.revision()) };
    // (what is noted as seen is how it stood before: a rule that an AI writes while this looks is seen the next time)
    for _ in 0..3 {
        let now = stamp();
        if now.0.is_none() || lock(&SEEN).get_or_insert_with(HashMap::new).get(&k.file) == Some(&now) { return; }
        if !agree_here(store, k) { lock(&SEEN).get_or_insert_with(HashMap::new).insert(k.file.clone(), now); return; }
    }
}

/// On a computer whose memory lives on the server: what was taught here goes there, and what was taught elsewhere comes here.
/// The server is asked for its own words each time: this computer's copy of them may be an old one. `whose`: which server it is.
#[cfg_attr(not(feature = "window"), allow(dead_code))]
pub fn with_the_server(ask: impl Fn(&str) -> Option<Value>, put: impl Fn(&Value) -> Value, dir: &Path, whose: &str, kept: &[Kept]) {
    let mut has: HashMap<String, String> = HashMap::new();
    for kind in ["about", "rule"] {
        let Some(v) = ask(&build_memory_query(Some(kind), None, None, false, 200)).filter(|v| v["ok"] == true && v["entries"].is_array()) else { return };
        has.extend(v.items("entries").filter_map(|e| Some((e.str("id")?.to_string(), e.str("content")?.to_string()))));
    }
    for k in kept {
        agree(dir, whose, || has.get(&k.id).cloned().unwrap_or_default(), k, |k, text, _| {
            put(&if text.is_empty() { json!({"action": "delete", "id": k.id}) } else { json!({"action": "upsert", "id": k.id, "kind": k.kind.as_str(), "title": k.title, "content": text, "project": k.project}) })["ok"] == true
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rig(name: &str) -> (MemoryStore, Kept) {
        let dir = paths::test_dir("memory-files").join(format!("{name}-{}", paths::random_hex(4)));
        fs::create_dir_all(&dir).unwrap();
        let store = MemoryStore::open(&dir.join("memory"));
        (store, Kept { id: RULES.into(), kind: MemoryKind::Rule, title: "House rules".into(), project: None, file: dir.join("House rules.md") })
    }
    fn file(k: &Kept, t: &str) { fs::write(&k.file, t).unwrap(); }
    fn both(store: &MemoryStore, k: &Kept) -> (Vec<String>, Vec<String>) {
        let own = |t: &str| lines(t).into_iter().map(str::to_string).collect::<Vec<_>>();
        (own(&store.get(&k.id).map(|e| e.content).unwrap_or_default()), own(&fs::read_to_string(&k.file).unwrap()))
    }

    #[test]
    fn a_rule_an_ai_saved_reaches_the_store() {
        let (store, k) = rig("taught");
        file(&k, "# House rules\n\n- Ask before spending.\n");
        assert!(agree_here(&store, &k));
        assert_eq!(both(&store, &k).0, ["- Ask before spending."]);
        file(&k, "# House rules\n\n- Ask before spending.\n- Never use Haiku.\n");
        assert!(agree_here(&store, &k));
        assert_eq!(both(&store, &k).0, ["- Ask before spending.", "- Never use Haiku."]);
        assert!(!agree_here(&store, &k), "nothing changed since");
    }

    #[test]
    fn two_lists_that_drifted_apart_lose_nothing() {
        let (store, k) = rig("drifted");
        store.upsert(&k.id, k.kind, "House rules", "# House rules\n\n- Shown in Settings.\n- In both.", None, vec![], "user").unwrap();
        file(&k, "# House rules\n\n- In both.\n- Only in the file.\n");
        assert!(agree_here(&store, &k));
        let want = vec!["- Shown in Settings.".to_string(), "- In both.".into(), "- Only in the file.".into()];
        assert_eq!(both(&store, &k), (want.clone(), want));
        assert!(fs::read_to_string(&k.file).unwrap().starts_with("# House rules\n\n- "), "the file keeps its heading");
    }

    #[test]
    fn what_is_taken_away_on_either_side_stays_away() {
        let (store, k) = rig("away");
        file(&k, "# House rules\n\n- One.\n- Two.\n- Three.\n");
        agree_here(&store, &k);
        // by an AI, in the file; and at the same time in Settings
        file(&k, "# House rules\n\n- One.\n- Three.\n- Four.\n");
        store.upsert(&k.id, k.kind, "House rules", "- One.\n- Two.\n- Five.", None, vec![], "user").unwrap();
        agree_here(&store, &k);
        let (a, b) = both(&store, &k);
        assert_eq!((a.clone(), a), (b, vec!["- One.".to_string(), "- Five.".into(), "- Four.".into()]));
        // all of it, in Settings
        store.delete(&k.id).unwrap();
        agree_here(&store, &k);
        assert!(both(&store, &k).1.is_empty());
    }

    #[test]
    fn many_chats_that_start_at_once_lose_no_rule() {
        for round in 0..40 {
            let (store, k) = rig("once");
            file(&k, "# House rules\n\n- Restrained palettes.\n");
            let gate = std::sync::Barrier::new(8);
            thread::scope(|s| for _ in 0..8 { s.spawn(|| { gate.wait(); look(&store, &k); }); });
            look(&store, &k);
            let (a, b) = both(&store, &k);
            assert_eq!((a, b), (vec!["- Restrained palettes.".to_string()], vec!["- Restrained palettes.".to_string()]), "round {round}");
        }
    }

    #[test]
    fn what_was_taught_while_the_server_was_away_gets_there_and_what_it_took_away_goes() {
        let (store, k) = rig("away-server");
        let servers = Mutex::new("- One.\n- Two.".to_string());
        let sync = || with_the_server(|_| Some(json!({"ok": true, "entries": [{"id": RULES, "content": *lock(&servers)}]})), |b| { *lock(&servers) = b.text("content").to_string(); json!({"ok": true}) }, store.dir(), "srv", std::slice::from_ref(&k));
        file(&k, "- One.\n- Two.\n");
        sync();
        look(&store, &k);
        // it is away: a rule is taught here, and this computer's own store hears of it
        file(&k, "- One.\n- Two.\n- Taught meanwhile.\n");
        look(&store, &k);
        assert_eq!(both(&store, &k).0.len(), 3);
        // and somebody took one away there
        *lock(&servers) = "- One.".into();
        sync();
        look(&store, &k);
        let want = vec!["- One.".to_string(), "- Taught meanwhile.".into()];
        assert_eq!((lock(&servers).lines().map(str::to_string).collect::<Vec<_>>(), both(&store, &k)), (want.clone(), (want.clone(), want)));
    }

    #[test]
    fn a_file_that_is_not_there_takes_nothing_away() {
        let (store, k) = rig("gone");
        file(&k, "- One.\n");
        agree_here(&store, &k);
        fs::remove_file(&k.file).unwrap();
        assert!(!agree_here(&store, &k));
        assert_eq!(store.get(&k.id).unwrap().content, "- One.");
    }

    #[test]
    fn what_cannot_be_stored_changes_neither() {
        let (store, k) = rig("refused");
        file(&k, "- One.\n");
        assert!(!agree(store.dir(), "", String::new, &k, |_, _, _| false));
        assert!(store.get(&k.id).is_none() && fs::read_to_string(&k.file).unwrap() == "- One.\n");
        assert!(agree_here(&store, &k), "and it is tried again");
    }

    #[test]
    fn a_chat_reads_what_was_just_saved() {
        let (store, k) = rig("look");
        file(&k, "- One.\n");
        look(&store, &k);
        assert_eq!(store.get(&k.id).unwrap().content, "- One.");
        file(&k, "- One.\n- Two, right after.\n");
        look(&store, &k);
        assert_eq!(store.get(&k.id).unwrap().content, "- One.\n- Two, right after.");
    }

    #[test]
    fn another_computers_old_copy_never_replaces_the_servers_rules() {
        let (store, k) = rig("server");
        store.upsert(&k.id, k.kind, "House rules", "- An old copy here.", None, vec![], "user").unwrap();
        file(&k, "- Taught here.\n");
        let sent = std::cell::RefCell::new(Vec::new());
        let server = |entries: Value| move |_: &str| Some(json!({"ok": true, "entries": entries.clone()}));
        with_the_server(server(json!([{"id": RULES, "content": "- The server's."}])), |b| { sent.borrow_mut().push(b.clone()); json!({"ok": true}) }, store.dir(), "srv", std::slice::from_ref(&k));
        assert_eq!(sent.borrow()[0]["content"], "- The server's.\n- Taught here.");
        assert_eq!(fs::read_to_string(&k.file).unwrap(), "# House rules\n\n- The server's.\n- Taught here.\n");
        // it cannot be asked: nothing is changed on either side
        file(&k, "- Alone.\n");
        with_the_server(|_| None, |b| { sent.borrow_mut().push(b.clone()); json!({"ok": true}) }, store.dir(), "srv", std::slice::from_ref(&k));
        assert!(sent.borrow().len() == 1 && fs::read_to_string(&k.file).unwrap() == "- Alone.\n");
    }
}
