//! Overview's Knowledge map: every note on the shelves the librarian searches is a point, and two notes joined by a
//! `[[wikilink]]` get a line between them.
//!
//! The folders (as the librarian's shelves read them), all in one layout: the top folder is a note's category, the
//! one below its section (categories.rs):
//! - `<home>/Knowledge`: every category (`Roblox/<NN Section>/`, `Roblox/Games/<Game>/`, `<Category>/Skills/<skill>/`,
//!   the user's own categories), the app's notes copied in once and the user's own
//! - the app's own `vault/`: Fridae's notes and skills (all of it before Knowledge is made)
//! - before the move into Knowledge, the old `<home>/notes` (as Other) and each Roblox game's `.fridae/notes`
//! - each plain project's notes, `<project>/.fridae/notes` (a category named for the project)
//!
//! A skill is one point (its SKILL.md, titled by its folder's name), so a `[[skill-name]]` link reaches it.
//!
//! GET /api/knowledge-graph is `{notes: [{id, title, group, category, section, sectionKind, kind, shelf, path, madeBy,
//! uses, state}],
//! links: [[a, b], ...], categories: [...]}` (group is the category; sectionKind is section, skills, game or top;
//! kind is note or skill; categories in Setup's order; madeBy is the first `create` line's `by` in the change history
//! (reviewer, ai, user...) or null, and uses and state, for a skill, come from skills.json). A link is resolved
//! the way the note apps do it: by file name, whatever the case, without its `|alias` or `#heading`. A link to no note
//! is left out, and two notes are joined once however many times they name each other. The answer is kept, keyed on
//! every note's path, size and time of change, so asking again is only a walk over the folders.
//!
//! GET /api/knowledge-note?path= reads one note, and POST /api/knowledge-open {path} opens it in the program that
//! opens Markdown files: only a `.md` file inside one of those folders (a skill's SKILL.md too), never through `..` or
//! a link that leads out.

use std::{
    collections::{hash_map::DefaultHasher, HashMap, HashSet},
    fs,
    hash::{Hash, Hasher},
    path::{Component, Path, PathBuf},
    sync::Mutex,
    time::UNIX_EPOCH,
};

use serde_json::{json, Value};

use crate::{paths::PATHS, projects};

/// The longest note that is read for its links or shown (a note far bigger than this is not a note).
const NOTE_CAP: u64 = 4 * 1024 * 1024;

/// How a folder's notes get their category and section.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// The app's own `vault/`, before the move into Knowledge: every category's notes and skills.
    Vault,
    /// The app's own `vault/` once Knowledge is made: only Fridae's own notes and skills (the rest were copied into
    /// Knowledge, and a note the user deleted there does not come back from the app).
    App,
    /// `<home>/Knowledge`: the category folders. The old flat `Skills/` of the vault download is not on the map.
    Knowledge,
    /// One category for every note in the folder: a plain project's name, or "Other" for the old notes folder.
    Fixed(String),
    /// A Roblox game's old `.fridae/notes` (before the move): its notes are a section of Roblox, named for the game.
    Game(String),
}

/// One folder of notes.
#[derive(Clone, Debug)]
pub struct Source {
    pub root: PathBuf,
    /// The librarian's shelf these notes are on (`vault`, `guides`, `team`, `game`, `yours`, `skills`).
    pub shelf: String,
    pub kind: Kind,
}

/// Every folder the map is made from, the ones that are not there left out: Knowledge first (the user's copy of a
/// note wins over the app's), then the app's vault, the old notes folder until the move, and each project's own
/// `.fridae/notes` (a plain project's notes; a Roblox game's only before the move, after it they are in Knowledge).
pub fn sources() -> Vec<Source> {
    let home = &PATHS.home;
    let know = crate::categories::knowledge(home);
    let made = crate::categories::made(home);
    let mut out = vec![
        Source { root: know.clone(), shelf: "vault".into(), kind: Kind::Knowledge },
        Source { root: PATHS.kit.join("vault"), shelf: "vault".into(), kind: if made { Kind::App } else { Kind::Vault } },
    ];
    let all = crate::notes::all_dir(home);
    if all != know {
        out.push(Source { root: all, shelf: "yours".into(), kind: Kind::Fixed("Other".into()) });
    }
    for p in projects::list() {
        let (Some(path), Some(name)) = (p["path"].as_str(), p["name"].as_str()) else { continue };
        let old = Path::new(path).join(".fridae").join("notes");
        let kind = if p["roblox"] == true { Kind::Game(name.to_string()) } else { Kind::Fixed(name.to_string()) };
        out.push(Source { root: old, shelf: "game".into(), kind });
    }
    out.into_iter().filter(|s| usable(&s.root)).collect()
}

/// A folder the map may walk: a real folder, never a link to one (a cloned game whose `.fridae/notes` leads
/// elsewhere on the disk is left out).
pub fn usable(root: &Path) -> bool {
    fs::symlink_metadata(root).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
}

/// How far down a folder is walked, and how many of its entries are looked at, at most.
const MAX_DEPTH: usize = 12;
const MAX_ENTRIES: usize = 5000;

/// A section's folder name without its number: "05 UI and UX" is "UI and UX".
fn section_name(folder: &str) -> String {
    let rest = folder.trim_start_matches(|c: char| c.is_ascii_digit());
    let rest = if rest.len() < folder.len() { rest.trim_start_matches([' ', '-', '_', '.']) } else { rest };
    if rest.is_empty() { folder.to_string() } else { rest.to_string() }
}

/// Where a note sits on the map: its category (the top folder; also its `group`, the colour), its section (the folder
/// below, without its number; "Skills"; a game's name) and what that section is, whether it is a note or a skill,
/// its shelf, and its title when that is not its file's name (a skill is named by its folder).
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub category: String,
    pub section: String,
    /// `section`, `skills`, `game` or `top` (straight in the category's folder)
    pub section_kind: &'static str,
    /// `note` or `skill`
    pub kind: &'static str,
    pub shelf: String,
    pub title: Option<String>,
}

fn place(category: &str, section: &str, section_kind: &'static str, shelf: &str) -> Place {
    Place { category: category.into(), section: section.into(), section_kind, kind: "note", shelf: shelf.into(), title: None }
}

/// The place of a note at `rel` (its path below the source's folder, with `/` between the parts). None: not on the
/// map (a skill's other files, the old flat vault skills, the rest of the app's vault once Knowledge is made).
pub fn place_of(source: &Source, rel: &str) -> Option<Place> {
    let parts: Vec<&str> = rel.split('/').collect();
    let n = parts.len();
    let app = matches!(source.kind, Kind::Vault | Kind::App);
    match &source.kind {
        Kind::Fixed(name) => return Some(place(name, "", "top", &source.shelf)),
        Kind::Game(name) => return Some(place(crate::categories::ROBLOX, name, "game", "game")),
        _ => {}
    }
    if source.kind == Kind::App && n > 1 && parts[0] != "Fridae" {
        return None;
    }
    if n == 1 {
        // a file straight in the folder: the app's start notes are Fridae's; Knowledge's House rules and the like
        return Some(if app { place("Fridae", "", "top", "guides") } else { place("Other", "", "top", &source.shelf) });
    }
    if parts[0] == crate::categories::SKILLS {
        return None; // the old flat vault skills (moved into their categories by the vault's relayout)
    }
    let shelf = |default: &str| -> String {
        if app && parts[0] == "Fridae" {
            match parts.get(1).filter(|_| n > 2).copied() {
                Some("Team") => "team".into(),
                Some("Data") => "vault".into(),
                _ => "guides".into(),
            }
        } else {
            default.into()
        }
    };
    if parts[1] == crate::categories::SKILLS {
        return match n {
            3 => Some(place(parts[0], "Skills", "skills", &shelf(&source.shelf))),
            4 if parts[3].eq_ignore_ascii_case("SKILL.md") => Some(Place { kind: "skill", title: Some(parts[2].to_string()), ..place(parts[0], "Skills", "skills", "skills") }),
            _ => None,
        };
    }
    if parts[0] == crate::categories::ROBLOX && parts[1] == crate::categories::GAMES {
        return Some(if n >= 4 { place(parts[0], parts[2], "game", "game") } else { place(parts[0], "Games", "section", "game") });
    }
    if n == 2 {
        return Some(place(parts[0], "", "top", &shelf(&source.shelf)));
    }
    Some(place(parts[0], &section_name(parts[1]), "section", &shelf(&source.shelf)))
}

/// Every Markdown file below `dir`, as (path, path below `root` with `/`), never through a link and leaving out
/// hidden files and folders (the note apps' settings, a trash folder) and `_` folders (the vault's tools and data).
/// Of a skill's folder (`<Category>/Skills/<skill>/`) only its SKILL.md is taken. At most MAX_DEPTH folders down, and
/// MAX_ENTRIES entries looked at in all (`budget` counts them down).
fn walk(root: &Path, dir: &Path, depth: usize, budget: &mut usize, out: &mut Vec<(PathBuf, String)>) {
    if depth > MAX_DEPTH {
        return;
    }
    let rel_of = |p: &Path| p.strip_prefix(root).unwrap_or(p).iter().map(|s| s.to_string_lossy().to_string()).collect::<Vec<_>>();
    let here = rel_of(dir);
    if here.len() == 3 && here[1] == crate::categories::SKILLS {
        let skill = dir.join("SKILL.md");
        if *budget > 0 && fs::symlink_metadata(&skill).is_ok_and(|m| m.is_file()) {
            *budget -= 1;
            out.push((skill.clone(), rel_of(&skill).join("/")));
        }
        return;
    }
    let Ok(read) = fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = read.flatten().take(*budget).collect();
    *budget -= entries.len();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().to_string();
        let Ok(ft) = e.file_type() else { continue };
        if name.starts_with('.') || ft.is_symlink() {
            continue;
        }
        let path = e.path();
        if ft.is_dir() {
            if !name.starts_with('_') {
                walk(root, &path, depth + 1, budget, out);
            }
        } else if ft.is_file() && name.to_lowercase().ends_with(".md") {
            out.push((path.clone(), rel_of(&path).join("/")));
        }
    }
}

/// One note found on the shelves.
struct Found {
    path: PathBuf,
    /// its path below its folder, in lower case, without `.md`, with `/` between the parts
    rel: String,
    /// which of the folders it is in
    source: usize,
    title: String,
    place: Place,
}

/// Every note in `sources`, in order. A note at the same place below two folders (a note copied from the app's vault
/// into Knowledge) is counted once, the first time. In Knowledge a note neither copied from the app nor given by the
/// vault is on the `yours` shelf.
fn found(sources: &[Source]) -> Vec<Found> {
    let mut out = Vec::new();
    let mut seen_rel: HashSet<String> = HashSet::new();
    for (k, s) in sources.iter().enumerate() {
        let (mut files, mut budget) = (Vec::new(), MAX_ENTRIES);
        walk(&s.root, &s.root, 0, &mut budget, &mut files);
        let shared = matches!(s.kind, Kind::Vault | Kind::App | Kind::Knowledge);
        let given = (s.kind == Kind::Knowledge).then(|| crate::categories::provenance(&s.root));
        for (path, rel) in files {
            if shared && !seen_rel.insert(rel.to_lowercase()) {
                continue;
            }
            let Some(mut place) = place_of(s, &rel) else { continue };
            if let Some((ship, vault)) = &given {
                if place.shelf == "vault" && !ship.contains(&rel) && !vault.contains(&rel) {
                    place.shelf = "yours".into();
                }
            }
            let title = place.title.clone().unwrap_or_else(|| path.file_stem().map(|t| t.to_string_lossy().to_string()).unwrap_or_default());
            let rel = rel.to_lowercase();
            let rel = rel.strip_suffix(".md").unwrap_or(&rel).to_string();
            out.push(Found { path, rel, source: k, title, place });
        }
    }
    out
}

/// Setup's order of the built-in categories, when the kit's categories.json cannot be read.
const CATEGORY_ORDER: [&str; 10] = ["Roblox", "UI and UX", "Coding workflow", "Product and UX research", "Documents", "Art and assets", "Cloud GPUs", "Writing", "Fridae", "Other"];

/// The categories on the map in Setup's order (the kit's categories.json), then the user's own by name.
fn category_order(notes: &[Found]) -> Vec<String> {
    let table: Vec<String> = fs::read_to_string(PATHS.kit.join("vault").join("Fridae").join("Data").join("categories.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v["categories"].as_array().map(|a| a.iter().filter_map(|c| c.as_str().map(str::to_string)).collect::<Vec<_>>()))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| CATEGORY_ORDER.iter().map(|c| c.to_string()).collect());
    let mut have: Vec<String> = Vec::new();
    for n in notes {
        if !have.contains(&n.place.category) {
            have.push(n.place.category.clone());
        }
    }
    let mut out: Vec<String> = table.iter().filter(|c| have.contains(c)).cloned().collect();
    let mut rest: Vec<String> = have.into_iter().filter(|c| !table.contains(c)).collect();
    rest.sort_by_key(|c| c.to_lowercase());
    out.extend(rest);
    out
}

/// The notes' signature: every folder, then each note's path, size and time of change. The same signature means
/// the same map.
fn signature(sources: &[Source], notes: &[Found]) -> u64 {
    let mut h = DefaultHasher::new();
    for s in sources {
        s.root.hash(&mut h);
        format!("{:?}", s.kind).hash(&mut h);
        // the change history and skills.json give notes their madeBy, uses and state
        if s.kind == Kind::Knowledge {
            for f in crate::skill_usage::learned_files(&s.root) {
                if let Ok(m) = fs::metadata(&f) {
                    m.len().hash(&mut h);
                    m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos()).hash(&mut h);
                }
            }
        }
    }
    for n in notes {
        n.path.hash(&mut h);
        format!("{:?}", n.place).hash(&mut h);
        if let Ok(m) = fs::metadata(&n.path) {
            m.len().hash(&mut h);
            m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos()).hash(&mut h);
        }
    }
    h.finish()
}

/// What a `[[link]]` names, as a key to look notes up by: the part before `|` (the words shown; in a table the `|`
/// is written `\|`) and before `#` (a heading or a block in it), with `/` between a path's parts, without `.md`,
/// in lower case. "Game B/Index" names a note whose path ends so; "Index" any note called that. None for an empty
/// link.
pub fn link_key(inner: &str) -> Option<String> {
    let target = inner.split('|').next().unwrap_or("");
    let target = target.strip_suffix('\\').unwrap_or(target);
    let target = target.split('#').next().unwrap_or("").trim().replace('\\', "/");
    let target = target.trim_start_matches("./").trim_start_matches('/').trim();
    let lower = target.to_lowercase();
    let key = lower.strip_suffix(".md").unwrap_or(&lower).trim().to_string();
    (!key.is_empty() && !key.ends_with('/')).then_some(key)
}

/// The note link `key` from note `from` names: with a path, a note whose own path ends with it; else, of the notes
/// by that name, one in the same folder, then one in the same source, then the first.
fn resolve(key: &str, from: usize, notes: &[Found], by_name: &HashMap<String, Vec<usize>>) -> Option<usize> {
    let name = key.rsplit('/').next().unwrap_or(key);
    let cands = by_name.get(name)?;
    if key.contains('/') {
        let tail = format!("/{key}");
        return cands.iter().copied().find(|&j| notes[j].rel == key || notes[j].rel.ends_with(&tail));
    }
    let f = &notes[from];
    let folder = |n: &Found| n.rel.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default();
    let here = folder(f);
    cands
        .iter()
        .copied()
        .min_by_key(|&j| {
            let n = &notes[j];
            if n.source == f.source && folder(n) == here { 0 } else if n.source == f.source { 1 } else { 2 }
        })
}

/// The insides of every `[[link]]` in a note's text (embeds `![[...]]` too), leaving out code blocks and `code`.
pub fn links_in(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        // the parts between backticks are code
        for (i, part) in line.split('`').enumerate() {
            if i % 2 == 1 {
                continue;
            }
            let mut rest = part;
            while let Some(a) = rest.find("[[") {
                let after = &rest[a + 2..];
                let Some(b) = after.find("]]") else { break };
                out.push(after[..b].to_string());
                rest = &after[b + 2..];
            }
        }
    }
    out
}

/// The map from a set of notes: each note's links resolved to the notes they name, each pair once. With it, for
/// each note (by path), what its links name: {link key: note id}, which the note's panel uses for its links.
fn build(sources: &[Source], notes: &[Found]) -> (Value, HashMap<String, Value>) {
    let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, n) in notes.iter().enumerate() {
        by_name.entry(n.title.to_lowercase()).or_default().push(i);
    }
    let mut pairs: HashSet<(usize, usize)> = HashSet::new();
    let mut links = Vec::new();
    let mut targets = HashMap::new();
    for (i, n) in notes.iter().enumerate() {
        if fs::metadata(&n.path).map(|m| m.len() > NOTE_CAP).unwrap_or(true) {
            continue;
        }
        let Ok(text) = fs::read_to_string(&n.path) else { continue };
        let mut mine = serde_json::Map::new();
        for inner in links_in(&text) {
            let Some(key) = link_key(&inner) else { continue };
            let Some(j) = resolve(&key, i, notes, &by_name) else { continue };
            mine.insert(key, json!(j));
            let pair = (i.min(j), i.max(j));
            if i != j && pairs.insert(pair) {
                links.push(json!([pair.0, pair.1]));
            }
        }
        targets.insert(n.path.display().to_string(), Value::Object(mine));
    }
    let categories = category_order(notes);
    // what Fridae learned (the change history and skills.json of each Knowledge folder)
    let learned: Vec<Option<(HashMap<String, String>, std::collections::BTreeMap<String, crate::skill_usage::Item>)>> =
        sources.iter().map(|s| (s.kind == Kind::Knowledge).then(|| crate::skill_usage::learned_in(&s.root))).collect();
    let notes: Vec<Value> = notes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let p = &n.place;
            let (mut made_by, mut uses, mut state) = (None, 0, "active");
            if let Some((made, skills)) = learned.get(n.source).and_then(|l| l.as_ref()) {
                if let Some(key) = crate::skill_usage::learned_key(&sources[n.source].root, &n.path) {
                    made_by = made.get(&key).cloned();
                    if let Some(it) = skills.get(&key) {
                        uses = it.uses;
                        state = it.state.as_str();
                        if made_by.is_none() && !it.made_by.is_empty() {
                            made_by = Some(it.made_by.clone());
                        }
                    }
                }
            }
            json!({"id": i, "title": n.title, "group": p.category, "category": p.category, "section": p.section, "sectionKind": p.section_kind,
                   "kind": p.kind, "shelf": p.shelf, "path": n.path.display().to_string(),
                   "madeBy": made_by, "uses": uses, "state": state})
        })
        .collect();
    (json!({"notes": notes, "links": links, "categories": categories}), targets)
}

/// The map kept from the last time, with its signature and how many times it has been made (for the checks).
#[derive(Default)]
pub struct Cache {
    sig: Option<u64>,
    value: Value,
    targets: HashMap<String, Value>,
    pub builds: usize,
}

/// The notes in `sources` and their signature: the walk over the folders, done without holding the cache.
fn look(sources: &[Source]) -> (Vec<Found>, u64) {
    let notes = found(sources);
    let sig = signature(sources, &notes);
    (notes, sig)
}

/// The map of `sources`, made again only when a note came, went or changed since the last time (the checks' way
/// in: `graph` does the same with the kept map, holding it only to read and to store).
#[cfg(test)]
pub fn graph_with(sources: &[Source], cache: &mut Cache) -> Value {
    let (notes, sig) = look(sources);
    if cache.sig != Some(sig) {
        (cache.value, cache.targets) = build(sources, &notes);
        cache.sig = Some(sig);
        cache.builds += 1;
    }
    cache.value.clone()
}

static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

fn cache() -> std::sync::MutexGuard<'static, Option<Cache>> {
    CACHE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Signature hash over live unified memory entries so 3D Knowledge graph cache invalidates on memory writes.
fn memory_signature(mem: &[crate::memory::MemoryEntry]) -> u64 {
    let mut h = DefaultHasher::new();
    for e in mem {
        e.id.hash(&mut h);
        e.hlc_ms.hash(&mut h);
        e.hlc_seq.hash(&mut h);
        e.title.hash(&mut h);
    }
    h.finish()
}

/// Appends unified memory entries (About you, House rules, Notes, Reflections) into a built graph JSON under
/// `"About me & Memory"` / project categories so all knowledge lives inside the 3D Knowledge viewer too.
fn append_unified_memory(value: &mut Value, mem: &[crate::memory::MemoryEntry]) {
    if mem.is_empty() {
        return;
    }
    let Some(obj) = value.as_object_mut() else { return };
    let Some(notes_arr) = obj.get("notes").and_then(Value::as_array).cloned() else { return };
    let Some(cats_arr) = obj.get("categories").and_then(Value::as_array).cloned() else { return };
    let mut notes_vec = notes_arr;
    let mut cats_vec: Vec<String> = cats_arr.iter().filter_map(|v| v.as_str().map(str::to_string)).collect();
    let mut next_id = notes_vec.len();
    let mut sorted = mem.to_vec();
    sorted.sort_by(|a, b| b.hlc_ms.cmp(&a.hlc_ms).then_with(|| a.id.cmp(&b.id)));
    for e in sorted.into_iter().take(200) {
        let (category, section) = match e.kind {
            crate::memory::MemoryKind::About => ("About me".to_string(), "What everyone knows".to_string()),
            crate::memory::MemoryKind::Rule => {
                let sec = e.project.as_deref().and_then(|p| Path::new(p).file_name().and_then(|n| n.to_str())).unwrap_or("Global rules");
                ("About me".to_string(), sec.to_string())
            }
            crate::memory::MemoryKind::Note | crate::memory::MemoryKind::Reflection => {
                let sec = e.project.as_deref().and_then(|p| Path::new(p).file_name().and_then(|n| n.to_str())).unwrap_or(if e.kind == crate::memory::MemoryKind::Reflection { "Reflections" } else { "Notes" });
                ("About me".to_string(), sec.to_string())
            }
        };
        if !cats_vec.contains(&category) {
            cats_vec.insert(0, category.clone());
        }
        let made_by = match e.source.as_str() {
            "reviewer" | "ai" | "user" => json!(e.source),
            _ => Value::Null,
        };
        notes_vec.push(json!({
            "id": next_id,
            "title": if e.title.trim().is_empty() { e.kind.as_str() } else { e.title.trim() },
            "group": category,
            "category": category,
            "section": section,
            "sectionKind": "memory",
            "kind": e.kind.as_str(),
            "shelf": "memory",
            "path": format!("memory://{}", e.id),
            "madeBy": made_by,
            "uses": 0,
            "state": "active",
        }));
        next_id += 1;
    }
    obj.insert("notes".into(), Value::Array(notes_vec));
    obj.insert("categories".into(), json!(cats_vec));
}

/// GET /api/knowledge-graph. The folders are walked, and a changed map made, without holding the kept map, so a
/// slow disk never holds up another call.
pub fn graph() -> Value {
    let sources = sources();
    let (notes, base_sig) = look(&sources);
    let mem = crate::memory::MemoryStore::shared().all_live();
    let mut h = DefaultHasher::new();
    base_sig.hash(&mut h);
    memory_signature(&mem).hash(&mut h);
    let sig = h.finish();
    if let Some(c) = cache().as_ref().filter(|c| c.sig == Some(sig)) {
        return c.value.clone();
    }
    let (mut value, targets) = build(&sources, &notes);
    append_unified_memory(&mut value, &mem);
    let mut guard = cache();
    let c = guard.get_or_insert_with(Cache::default);
    (c.value, c.targets, c.sig) = (value.clone(), targets, Some(sig));
    c.builds += 1;
    value
}

const NOT_A_NOTE: &str = "That is not one of your notes.";

/// The real path of a note the page asked for, when it is a `.md` file inside one of the folders: never a network
/// path, never one with `..` in it, never one outside the folders as written (looked at before the disk is), and
/// never one that a link leads outside them.
pub fn note_path(path: &str, sources: &[Source]) -> Result<PathBuf, String> {
    let given = Path::new(path);
    let network = path.starts_with("\\\\") || path.starts_with("//");
    if path.is_empty() || network || !given.is_absolute() || given.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(NOT_A_NOTE.into());
    }
    if !path.to_lowercase().ends_with(".md") || !sources.iter().any(|s| given.starts_with(&s.root) && given != s.root) {
        return Err(NOT_A_NOTE.into());
    }
    let real = given.canonicalize().map_err(|_| "That note is gone.".to_string())?;
    if !real.is_file() || !real.extension().is_some_and(|e| e.eq_ignore_ascii_case("md")) {
        return Err(NOT_A_NOTE.into());
    }
    let inside = sources.iter().filter_map(|s| s.root.canonicalize().ok()).any(|root| real.starts_with(&root) && real != root);
    if !inside {
        return Err(NOT_A_NOTE.into());
    }
    Ok(real)
}

/// One note's text, or why it cannot be shown.
pub fn read_note(path: &str, sources: &[Source]) -> Value {
    match note_path(path, sources) {
        Ok(real) => {
            if fs::metadata(&real).map(|m| m.len() > NOTE_CAP).unwrap_or(true) {
                return json!({"ok": false, "error": "That note is too big to show here."});
            }
            // what its links name, from the kept map ({} before the map is made)
            let targets = cache().as_ref().and_then(|c| c.targets.get(path).cloned()).unwrap_or_else(|| json!({}));
            match fs::read(&real) {
                Ok(bytes) => json!({"ok": true, "text": String::from_utf8_lossy(&bytes), "path": path, "targets": targets}),
                Err(_) => json!({"ok": false, "error": "That note could not be read."}),
            }
        }
        Err(why) => json!({"ok": false, "error": why}),
    }
}

/// GET /api/knowledge-note?path=
pub fn note(path: &str) -> Value {
    if let Some(mem_id) = path.strip_prefix("memory://") {
        let Some(entry) = crate::memory::MemoryStore::shared().get(mem_id) else {
            return json!({"ok": false, "error": "Memory entry not found."});
        };
        let heading = if entry.title.trim().is_empty() { entry.kind.as_str() } else { entry.title.trim() };
        let body = if entry.content.trim().is_empty() {
            format!("# {heading}\n\n*(No content)*")
        } else {
            format!("# {heading}\n\n{}", entry.content)
        };
        return json!({
            "ok": true,
            "text": body,
            "path": path,
            "targets": {},
            "memory_id": entry.id,
            "memory_kind": entry.kind.as_str(),
        });
    }
    read_note(path, &sources())
}

/// A path as other programs take it: on Windows the real path comes back as `\\?\C:\...`, which an editor
/// may not open, so that start is taken off.
pub fn plain(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    PathBuf::from(s.strip_prefix(r"\\?\").map(str::to_string).unwrap_or_else(|| s.to_string()))
}

/// POST /api/knowledge-open {path}: the note opens in the program this computer opens Markdown files with.
pub fn open(path: &str) -> Value {
    match note_path(path, &sources()) {
        Ok(real) => match crate::paths::open_that(plain(&real)) {
            Ok(()) => json!({"ok": true}),
            Err(_) => json!({"ok": false, "error": "Nothing on this computer opens Markdown files."}),
        },
        Err(why) => json!({"ok": false, "error": why}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    fn dir(name: &str) -> PathBuf {
        let d = crate::paths::test_dir("knowledge-graph").join(name);
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn titles(v: &Value) -> Vec<String> {
        v["notes"].as_array().unwrap().iter().map(|n| n["title"].as_str().unwrap().to_string()).collect()
    }

    /// The links as pairs of titles, each pair in name order, sorted.
    fn joined(v: &Value) -> Vec<(String, String)> {
        let t = titles(v);
        let mut out: Vec<(String, String)> = v["links"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| {
                let (a, b) = (t[l[0].as_u64().unwrap() as usize].clone(), t[l[1].as_u64().unwrap() as usize].clone());
                if a <= b { (a, b) } else { (b, a) }
            })
            .collect();
        out.sort();
        out
    }

    #[test]
    fn link_keys_drop_alias_heading_and_case() {
        assert_eq!(link_key("Menu Motion").as_deref(), Some("menu motion"));
        assert_eq!(link_key("Menu Motion|the menus").as_deref(), Some("menu motion"));
        assert_eq!(link_key("Menu Motion#Easing|easing").as_deref(), Some("menu motion"));
        assert_eq!(link_key("Menu Motion#^block").as_deref(), Some("menu motion"));
        assert_eq!(link_key("05 UI and UX/Menu Motion.md").as_deref(), Some("05 ui and ux/menu motion"));
        assert_eq!(link_key("#Only a heading"), None);
        assert_eq!(link_key("  "), None);
        assert_eq!(links_in("a [[One]] b [[Two|2]]\n`[[Not code]]`\n```\n[[Not fenced]]\n```\n![[Three]]"), vec!["One", "Two|2", "Three"]);
    }

    #[test]
    fn links_resolve_by_name_once_and_skip_missing() {
        let root = dir("links");
        write(&root.join("Roblox/05 UI and UX/Menu Motion.md"), "See [[tweening basics|tweens]] and [[Tweening Basics#Easing]].\n[[Nowhere]] [[Menu Motion]]");
        write(&root.join("Roblox/02 Luau Scripting/Tweening Basics.md"), "Back to [[menu motion]]. And [[Menu Motion]] again.");
        write(&root.join("Fridae/Guides/Start.md"), "[[MENU MOTION]] [[Tweening Basics]] [[Start]]");
        let sources = vec![Source { root: root.clone(), shelf: "vault".into(), kind: Kind::Vault }];
        let v = graph_with(&sources, &mut Cache::default());
        assert_eq!(titles(&v).len(), 3);
        assert_eq!(
            joined(&v),
            vec![
                ("Menu Motion".to_string(), "Start".to_string()),
                ("Menu Motion".to_string(), "Tweening Basics".to_string()),
                ("Start".to_string(), "Tweening Basics".to_string()),
            ],
            "alias, heading and case resolve; a missing note and a link to itself do not; each pair once"
        );
    }

    #[test]
    fn places_come_from_category_and_section_folders() {
        let at = |c: &str, sec: &str, sk: &'static str, shelf: &str| place(c, sec, sk, shelf);
        let vault = Source { root: PathBuf::from("/v"), shelf: "vault".into(), kind: Kind::Vault };
        let g = |rel: &str| place_of(&vault, rel);
        assert_eq!(g("Roblox/05 UI and UX/Menus/Menu Motion.md"), Some(at("Roblox", "UI and UX", "section", "vault")));
        assert_eq!(g("Roblox/22 Anti-Exploit and Security/X.md"), Some(at("Roblox", "Anti-Exploit and Security", "section", "vault")));
        assert_eq!(g("Roblox/00 Start Here.md"), Some(at("Roblox", "", "top", "vault")));
        assert_eq!(g("Fridae/Team/designer.md"), Some(at("Fridae", "Team", "section", "team")));
        assert_eq!(g("Fridae/Data/notes.md"), Some(at("Fridae", "Data", "section", "vault")));
        assert_eq!(g("Start Here.md"), Some(at("Fridae", "", "top", "guides")));
        let skill = g("Roblox/Skills/game-bible/SKILL.md").unwrap();
        assert_eq!((skill.kind, skill.title.as_deref(), skill.section_kind, skill.shelf.as_str()), ("skill", Some("game-bible"), "skills", "skills"));
        assert_eq!(g("Roblox/Skills/vfx/references/vfx-basics.md"), None, "a skill's other files are the skill's");
        assert_eq!(g("UI and UX/Skills/unslop/SKILL.md").unwrap().category, "UI and UX");
        // once Knowledge is made, the app's vault gives only Fridae's own
        let app = Source { kind: Kind::App, ..vault.clone() };
        assert_eq!(place_of(&app, "Roblox/05 UI and UX/Menu Motion.md"), None);
        assert_eq!(place_of(&app, "Fridae/Skills/critic/SKILL.md").unwrap().title.as_deref(), Some("critic"));
        assert_eq!(place_of(&app, "Start Here.md"), Some(at("Fridae", "", "top", "guides")));
        let know = Source { root: PathBuf::from("/k"), shelf: "vault".into(), kind: Kind::Knowledge };
        assert_eq!(place_of(&know, "Roblox/08 Animation/Rigs.md"), Some(at("Roblox", "Animation", "section", "vault")));
        assert_eq!(place_of(&know, "Roblox/Games/Obby Rush/Lava.md"), Some(at("Roblox", "Obby Rush", "game", "game")));
        assert_eq!(place_of(&know, "Skills/deploy/SKILL.md"), None, "the old flat vault skills are not on the map");
        assert_eq!(place_of(&know, "Writing/Story bible/World.md"), Some(at("Writing", "Story bible", "section", "vault")));
        assert_eq!(place_of(&know, "Writing/Goals.md"), Some(at("Writing", "", "top", "vault")));
        assert_eq!(place_of(&know, "House rules.md"), Some(at("Other", "", "top", "vault")));
        let site = Source { root: PathBuf::from("/s"), shelf: "game".into(), kind: Kind::Fixed("Shop site".into()) };
        assert_eq!(place_of(&site, "a/b.md"), Some(at("Shop site", "", "top", "game")));
        let game = Source { root: PathBuf::from("/g"), shelf: "game".into(), kind: Kind::Game("Obby Rush".into()) };
        assert_eq!(place_of(&game, "Lava.md"), Some(at("Roblox", "Obby Rush", "game", "game")));
        assert_eq!(section_name("05 UI and UX"), "UI and UX");
        assert_eq!(section_name("Ideas"), "Ideas");
        assert_eq!(section_name("2026"), "2026");
    }

    #[test]
    fn knowledge_notes_carry_category_section_and_whose_they_are() {
        let root = dir("knowledge-layout");
        let (know, vault) = (root.join("Knowledge"), root.join("vault"));
        write(&know.join("Roblox/02 Luau Scripting/Tweening.md"), "[[game-bible]] [[Lava stage]]");
        write(&know.join("Roblox/02 Luau Scripting/My trick.md"), "[[Tweening]]");
        write(&know.join("Roblox/Skills/game-bible/SKILL.md"), "---\nname: game-bible\n---\n[[Tweening]]");
        write(&know.join("Roblox/Skills/game-bible/references/more.md"), "not a point");
        write(&know.join("Roblox/Games/Obby Rush/Lava stage.md"), "x");
        write(&know.join("Writing/Voice.md"), "x");
        write(&know.join("Roblox/_tools/readme.md"), "the vault's tools");
        write(&know.join(".fridae-vault/shipped.json"), r#"{"files": {"Roblox/02 Luau Scripting/Tweening.md": "h"}}"#);
        write(&vault.join("Roblox/02 Luau Scripting/Tweening.md"), "the app's copy");
        write(&vault.join("Fridae/Skills/critic/SKILL.md"), "x");
        let sources = vec![
            Source { root: know.clone(), shelf: "vault".into(), kind: Kind::Knowledge },
            Source { root: vault, shelf: "vault".into(), kind: Kind::App },
        ];
        let v = graph_with(&sources, &mut Cache::default());
        let by: HashMap<String, Value> = v["notes"].as_array().unwrap().iter().map(|n| (n["title"].as_str().unwrap().to_string(), n.clone())).collect();
        assert_eq!(by.len(), 6, "{:?}", titles(&v));
        assert!(by["Tweening"]["path"].as_str().unwrap().contains("Knowledge"), "the user's copy wins");
        assert_eq!((by["Tweening"]["shelf"].as_str(), by["My trick"]["shelf"].as_str()), (Some("vault"), Some("yours")));
        assert_eq!((by["game-bible"]["kind"].as_str(), by["game-bible"]["sectionKind"].as_str()), (Some("skill"), Some("skills")));
        assert_eq!((by["Lava stage"]["section"].as_str(), by["Lava stage"]["sectionKind"].as_str(), by["Lava stage"]["group"].as_str()), (Some("Obby Rush"), Some("game"), Some("Roblox")));
        assert_eq!(by["critic"]["category"], "Fridae");
        assert_eq!(by["Voice"]["category"], "Writing");
        assert_eq!(v["categories"], json!(["Roblox", "Writing", "Fridae"]), "Setup's order");
        assert_eq!(joined(&v), vec![("Lava stage".to_string(), "Tweening".to_string()), ("My trick".to_string(), "Tweening".to_string()), ("Tweening".to_string(), "game-bible".to_string())]);
        // a skill's SKILL.md opens like a note
        let skill = by["game-bible"]["path"].as_str().unwrap().to_string();
        assert_eq!(read_note(&skill, &sources)["ok"], true);
    }

    #[test]
    fn notes_found_once_without_hidden_or_skills() {
        let root = dir("found");
        let (vault, know, mine) = (root.join("vault"), root.join("Knowledge"), root.join("notes"));
        write(&vault.join("Roblox/08 Animation/Rigs.md"), "x");
        write(&vault.join(".obsidian/workspace.md"), "x");
        write(&vault.join(".trash/Old.md"), "x");
        write(&know.join("Roblox/08 Animation/Rigs.md"), "the downloaded copy");
        write(&know.join("Roblox/08 Animation/Walk Cycles.md"), "[[Rigs]]");
        write(&know.join("Skills/deploy/SKILL.md"), "x");
        write(&mine.join("Shop ideas.md"), "[[walk cycles]]");
        write(&mine.join("picture.png"), "x");
        let sources = vec![
            Source { root: vault, shelf: "vault".into(), kind: Kind::Vault },
            Source { root: know, shelf: "vault".into(), kind: Kind::Knowledge },
            Source { root: mine, shelf: "yours".into(), kind: Kind::Fixed("Your notes".into()) },
        ];
        let v = graph_with(&sources, &mut Cache::default());
        assert_eq!(titles(&v), vec!["Rigs", "Walk Cycles", "Shop ideas"]);
        let groups: Vec<&str> = v["notes"].as_array().unwrap().iter().map(|n| n["group"].as_str().unwrap()).collect();
        assert_eq!(groups, vec!["Roblox", "Roblox", "Your notes"]);
        let sections: Vec<&str> = v["notes"].as_array().unwrap().iter().map(|n| n["section"].as_str().unwrap()).collect();
        assert_eq!(sections, vec!["Animation", "Animation", ""]);
        assert_eq!(v["notes"][2]["shelf"], "yours");
        assert_eq!(joined(&v).len(), 2);
    }

    #[test]
    fn the_map_is_kept_until_a_note_changes() {
        let root = dir("cache");
        let a = root.join("A.md");
        write(&a, "[[B]]");
        write(&root.join("B.md"), "b");
        let sources = vec![Source { root: root.clone(), shelf: "yours".into(), kind: Kind::Fixed("Your notes".into()) }];
        let mut cache = Cache::default();
        let first = graph_with(&sources, &mut cache);
        let again = graph_with(&sources, &mut cache);
        assert_eq!((cache.builds, &first), (1, &again), "asked again with nothing changed: the kept map");
        // a note changed (its time of change moved on): made again
        write(&a, "[[B]] [[C]]");
        fs::File::options().write(true).open(&a).unwrap().set_modified(SystemTime::now() + Duration::from_secs(5)).unwrap();
        graph_with(&sources, &mut cache);
        assert_eq!(cache.builds, 2);
        // a new note: made again, and the link to it now resolves
        write(&root.join("C.md"), "c");
        let v = graph_with(&sources, &mut cache);
        assert_eq!(cache.builds, 3);
        assert_eq!(joined(&v), vec![("A".to_string(), "B".to_string()), ("A".to_string(), "C".to_string())]);
        // a note gone
        fs::remove_file(root.join("B.md")).unwrap();
        let v = graph_with(&sources, &mut cache);
        assert_eq!((cache.builds, joined(&v)), (4, vec![("A".to_string(), "C".to_string())]));
    }

    #[test]
    fn only_notes_inside_the_folders_are_read() {
        let root = dir("read");
        let (notes, outside) = (root.join("notes"), root.join("outside"));
        write(&notes.join("Menu.md"), "# Menu\nhello");
        write(&notes.join("deep/Inner.md"), "inner");
        write(&notes.join("secret.txt"), "not markdown");
        write(&outside.join("Private.md"), "private");
        let sources = vec![Source { root: notes.clone(), shelf: "yours".into(), kind: Kind::Fixed("Your notes".into()) }];
        let s = |p: &Path| p.display().to_string();
        let ok = read_note(&s(&notes.join("Menu.md")), &sources);
        assert_eq!((ok["ok"].as_bool(), ok["text"].as_str()), (Some(true), Some("# Menu\nhello")));
        assert_eq!(read_note(&s(&notes.join("deep/Inner.md")), &sources)["ok"], true);
        assert_eq!(read_note(&s(&outside.join("Private.md")), &sources)["ok"], false, "a note outside the folders");
        assert_eq!(read_note(&format!("{}/../outside/Private.md", s(&notes)), &sources)["ok"], false, "climbing out with ..");
        assert_eq!(read_note(&format!("{}/deep/../Menu.md", s(&notes)), &sources)["ok"], false, "any .. at all");
        assert_eq!(read_note(&s(&notes.join("secret.txt")), &sources)["ok"], false, "not Markdown");
        assert_eq!(read_note(&s(&notes), &sources)["ok"], false, "the folder itself");
        assert_eq!(read_note("Menu.md", &sources)["ok"], false, "a path that is not whole");
        assert_eq!(read_note("", &sources)["ok"], false);
        assert_eq!(read_note(&s(&notes.join("Gone.md")), &sources)["ok"], false);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outside.join("Private.md"), notes.join("Link.md")).unwrap();
            assert_eq!(read_note(&s(&notes.join("Link.md")), &sources)["ok"], false, "a link that leads out");
            std::os::unix::fs::symlink(&outside, notes.join("Away")).unwrap();
            assert_eq!(read_note(&s(&notes.join("Away/Private.md")), &sources)["ok"], false, "a folder link that leads out");
            // and the map never follows them either
            let v = graph_with(&sources, &mut Cache::default());
            assert_eq!(titles(&v), vec!["Menu", "Inner"]);
        }
    }

    fn src(root: &Path, kind: Kind) -> Source {
        Source { root: root.to_path_buf(), shelf: "x".into(), kind }
    }

    /// For each note (by title and folder), the notes its links lead to.
    fn led(v: &Value, from: &str) -> Vec<String> {
        let notes = v["notes"].as_array().unwrap();
        let name = |i: u64| {
            let n = &notes[i as usize];
            let p = n["path"].as_str().unwrap().replace('\\', "/");
            let parent = p.rsplit('/').nth(1).unwrap_or("").to_string();
            format!("{}/{}", parent, n["title"].as_str().unwrap())
        };
        let mut out: Vec<String> = v["links"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|l| {
                let (a, b) = (name(l[0].as_u64().unwrap()), name(l[1].as_u64().unwrap()));
                if a == from { Some(b) } else if b == from { Some(a) } else { None }
            })
            .collect();
        out.sort();
        out
    }

    #[test]
    fn same_names_resolve_by_path_then_source_then_folder() {
        let root = dir("same-names");
        let (a, b, mine) = (root.join("game a"), root.join("game b"), root.join("notes"));
        write(&a.join("House rules.md"), "[[Index]] and [[Game B/Index]] and [[Lava|the lava]]");
        write(&a.join("Index.md"), "a's index");
        write(&a.join("deep/Lava.md"), "a's deep lava");
        write(&a.join("Lava.md"), "a's lava");
        write(&b.join("Game B/Index.md"), "b's index, a folder down");
        write(&b.join("House rules.md"), r"[[index]] | table: [[Lava\|lava]] [[Nowhere/Index]]");
        write(&b.join("Lava.md"), "b's lava");
        write(&mine.join("Mine.md"), "[[Index]]");
        let sources = vec![src(&a, Kind::Fixed("A".into())), src(&b, Kind::Fixed("B".into())), src(&mine, Kind::Fixed("Your notes".into()))];
        let v = graph_with(&sources, &mut Cache::default());
        assert_eq!(led(&v, "game a/House rules"), vec!["Game B/Index", "game a/Index", "game a/Lava"], "same source and folder first; a path picks by its ending");
        assert_eq!(led(&v, "game b/House rules"), vec!["Game B/Index", "game b/Lava"], "its own source's notes; a table's \\| alias; a path that ends nowhere is no link");
        assert_eq!(led(&v, "notes/Mine"), vec!["game a/Index"], "no note of that name in its own source: the first one");
        assert_eq!(link_key("Lava\\").as_deref(), Some("lava"));
        assert_eq!(link_key("Game B\\Index.md#Top").as_deref(), Some("game b/index"));
    }

    #[test]
    fn a_folder_that_is_a_link_is_not_walked_and_the_walk_has_limits() {
        let root = dir("limits");
        let real = root.join("real");
        write(&real.join("Note.md"), "x");
        assert!(usable(&real));
        assert!(!usable(&root.join("missing")));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&real, root.join("linked")).unwrap();
            assert!(!usable(&root.join("linked")), "a source folder that is a link is left out");
        }
        // twelve folders down is walked, thirteen is not
        let mut deep = real.clone();
        for k in 0..13 {
            deep = deep.join(format!("d{k}"));
            write(&deep.join(format!("At {}.md", k + 1)), "x");
        }
        let v = graph_with(&[src(&real, Kind::Fixed("A".into()))], &mut Cache::default());
        let t = titles(&v);
        assert!(t.contains(&"At 12".to_string()) && !t.contains(&"At 13".to_string()), "{t:?}");
        // at most MAX_ENTRIES entries are looked at
        let many = root.join("many");
        fs::create_dir_all(&many).unwrap();
        for k in 0..MAX_ENTRIES + 20 {
            fs::write(many.join(format!("n{k:05}.md")), "").unwrap();
        }
        let v = graph_with(&[src(&many, Kind::Fixed("A".into()))], &mut Cache::default());
        assert_eq!(titles(&v).len(), MAX_ENTRIES);
    }

    #[test]
    fn a_path_is_checked_before_the_disk_is_touched() {
        let root = dir("lexical");
        let notes = root.join("notes");
        write(&notes.join("Menu.md"), "x");
        let sources = vec![src(&notes, Kind::Fixed("Your notes".into()))];
        assert_eq!(note_path(r"\\server\share\Menu.md", &sources), Err(NOT_A_NOTE.to_string()), "a network path");
        assert_eq!(note_path("//server/share/Menu.md", &sources), Err(NOT_A_NOTE.to_string()));
        // outside the folders and not there: refused as not a note, not looked for ("That note is gone.")
        let away = root.join("elsewhere").join("Gone.md");
        assert_eq!(note_path(&away.display().to_string(), &sources), Err(NOT_A_NOTE.to_string()));
        assert!(note_path(&notes.join("Menu.md").display().to_string(), &sources).is_ok());
        assert_eq!(plain(Path::new(r"\\?\C:\Users\me\notes\Menu.md")), PathBuf::from(r"C:\Users\me\notes\Menu.md"));
        assert_eq!(plain(Path::new("/home/me/notes/Menu.md")), PathBuf::from("/home/me/notes/Menu.md"));
    }

    #[test]
    fn learned_notes_carry_made_by_and_state() {
        let root = dir("learned-meta");
        let know = root.join("Knowledge");
        let shipped = know.join("Roblox/05 UI and UX/Shipped Guide.md");
        let rev_note = know.join("Roblox/Games/Obby/Blue Palette.md");
        let ai_note = know.join("UI and UX/Rounded Corners.md");
        let user_note = know.join("UI and UX/My Own Note.md");
        let stale_skill = know.join("UI and UX/Skills/menu-fades/SKILL.md");
        let archived_skill = know.join("UI and UX/Skills/old-one/SKILL.md");
        write(&shipped, "shipped");
        write(&rev_note, "blue");
        write(&ai_note, "rounded");
        write(&user_note, "mine");
        write(&stale_skill, "---\nname: menu-fades\n---\nFade.\n");
        write(&archived_skill, "---\nname: old-one\n---\nOld.\n");
        write(&know.join(".fridae-vault/shipped.json"), r#"{"files": {"Roblox/05 UI and UX/Shipped Guide.md": "h"}}"#);

        let learn = know.join(".fridae-learning");
        let ledger = [
            json!({"id": "1-a", "at": 100.0, "by": "reviewer", "kind": "note", "action": "create", "path": rev_note}),
            json!({"id": "2-b", "at": 110.0, "by": "user", "kind": "note", "action": "edit", "path": rev_note}),
            json!({"id": "3-c", "at": 120.0, "by": "ai:c17", "kind": "note", "action": "create", "path": ai_note}),
            json!({"id": "4-d", "at": 130.0, "by": "user", "kind": "note", "action": "create", "path": user_note}),
            json!({"id": "5-e", "at": 140.0, "by": "reviewer", "kind": "skill", "action": "create", "path": stale_skill}),
            json!({"id": "6-f", "at": 150.0, "by": "ai:c9", "kind": "skill", "action": "create", "path": archived_skill}),
        ];
        write(&learn.join("ledger.jsonl"), &(ledger.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n") + "\n"));
        let skills_json = json!({
            "format": 1,
            "skills": {
                "UI and UX/Skills/menu-fades": {"made_by": "reviewer", "made_at": 140.0, "uses": 4, "last_used": 145.0, "state": "stale", "pinned": false},
                "UI and UX/Skills/old-one": {"made_by": "ai", "made_at": 150.0, "uses": 1, "last_used": 150.0, "state": "archived", "pinned": false}
            }
        });
        write(&learn.join("skills.json"), skills_json.to_string().as_str());

        let sources = vec![Source { root: know.clone(), shelf: "vault".into(), kind: Kind::Knowledge }];
        let mut cache = Cache::default();
        let v = graph_with(&sources, &mut cache);
        let by: HashMap<String, Value> = v["notes"].as_array().unwrap().iter().map(|n| (n["title"].as_str().unwrap().to_string(), n.clone())).collect();

        assert_eq!(by["Shipped Guide"]["madeBy"], Value::Null);
        assert_eq!(by["Shipped Guide"]["uses"], 0);
        assert_eq!(by["Shipped Guide"]["state"], "active");

        assert_eq!(by["Blue Palette"]["madeBy"], "reviewer", "first create line wins over later user edit");
        assert_eq!(by["Blue Palette"]["state"], "active");

        assert_eq!(by["Rounded Corners"]["madeBy"], "ai");
        assert_eq!(by["My Own Note"]["madeBy"], "user");

        assert_eq!(by["menu-fades"]["madeBy"], "reviewer");
        assert_eq!(by["menu-fades"]["uses"], 4);
        assert_eq!(by["menu-fades"]["state"], "stale");

        assert_eq!(by["old-one"]["madeBy"], "ai");
        assert_eq!(by["old-one"]["uses"], 1);
        assert_eq!(by["old-one"]["state"], "archived");

        // updating skills.json invalidates the cached graph even when no .md file changed
        let updated = json!({
            "format": 1,
            "skills": {
                "UI and UX/Skills/menu-fades": {"made_by": "reviewer", "made_at": 140.0, "uses": 5, "last_used": 200.0, "state": "active", "pinned": false},
                "UI and UX/Skills/old-one": {"made_by": "ai", "made_at": 150.0, "uses": 1, "last_used": 150.0, "state": "archived", "pinned": false}
            }
        });
        write(&learn.join("skills.json"), &updated.to_string());
        fs::File::options().write(true).open(learn.join("skills.json")).unwrap()
            .set_modified(SystemTime::now() + Duration::from_secs(5)).unwrap();
        let v2 = graph_with(&sources, &mut cache);
        assert_eq!(cache.builds, 2);
        let by2: HashMap<String, Value> = v2["notes"].as_array().unwrap().iter().map(|n| (n["title"].as_str().unwrap().to_string(), n.clone())).collect();
        assert_eq!(by2["menu-fades"]["uses"], 5);
        assert_eq!(by2["menu-fades"]["state"], "active");
    }

    #[test]
    fn unified_memory_entries_are_appended_and_readable_via_memory_scheme() {
        let mut graph_val = json!({"notes": [], "links": [], "categories": []});
        let entry = crate::memory::MemoryEntry {
            id: "about/you".into(),
            kind: crate::memory::MemoryKind::About,
            title: "About you".into(),
            content: "Prefers dark theme and concise diffs.".into(),
            project: None,
            tags: vec!["profile".into()],
            hlc_ms: 1_700_000_000_000,
            hlc_seq: 0,
            node_id: "local".into(),
            source: "user".into(),
            deleted: false,
        };
        append_unified_memory(&mut graph_val, &[entry]);
        let notes = graph_val["notes"].as_array().unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0]["path"], "memory://about/you");
        assert_eq!(notes[0]["category"], "About me");
        let missing = note("memory://definitely-missing-entry");
        assert_eq!(missing["ok"], false);
    }
}
