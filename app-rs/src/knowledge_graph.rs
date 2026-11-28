//! Overview's Knowledge map: every note on the shelves the librarian searches is a point, and two notes joined by a
//! `[[wikilink]]` get a line between them.
//!
//! The shelves' folders (as `rbxvault.SHELVES` reads them):
//! - the app's own `vault/`: `vault/Roblox/<NN Section>/...` and `vault/Fridae/{Guides,Team,Data}`
//! - `<home>/Knowledge`, when it is there (the downloaded guides, and the one vault the user's notes move into)
//! - the user's notes, `<home>/notes`
//! - each project's game notes, `<project>/.fridae/notes`
//!
//! GET /api/knowledge-graph is `{notes: [{id, title, group, shelf, path}], links: [[a, b], ...]}`. A link is resolved
//! the way the note apps do it: by file name, whatever the case, without its `|alias` or `#heading`. A link to no note
//! is left out, and two notes are joined once however many times they name each other. The answer is kept, keyed on
//! every note's path, size and time of change, so asking again is only a walk over the folders.
//!
//! GET /api/knowledge-note?path= reads one note, and POST /api/knowledge-open {path} opens it in the program that
//! opens Markdown files: only a `.md` file inside one of those folders, never through `..` or a link that leads out.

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

/// How a folder's notes get their group (the colour on the map).
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// The app's own vault: a Roblox note's section, "Fridae guides", "Fridae team" or "Fridae data".
    Vault,
    /// `<home>/Knowledge`: grouped like the vault, other folders by their own name. Its skills are not notes.
    Knowledge,
    /// One group for every note in the folder: "Your notes", or a game's name.
    Fixed(String),
}

/// One folder of notes.
#[derive(Clone, Debug)]
pub struct Source {
    pub root: PathBuf,
    /// The librarian's shelf these notes are on (`vault`, `guides`, `team`, `game`, `yours`).
    pub shelf: String,
    pub kind: Kind,
}

/// Every folder the map is made from, the ones that are not there left out.
pub fn sources() -> Vec<Source> {
    let mut out = vec![
        Source { root: PATHS.kit.join("vault"), shelf: "vault".into(), kind: Kind::Vault },
        Source { root: PATHS.home.join("Knowledge"), shelf: "vault".into(), kind: Kind::Knowledge },
        Source { root: crate::notes::all_dir(&PATHS.home), shelf: "yours".into(), kind: Kind::Fixed("Your notes".into()) },
    ];
    for p in projects::list() {
        let (Some(path), Some(name)) = (p["path"].as_str(), p["name"].as_str()) else { continue };
        out.push(Source { root: crate::notes::game_dir(Path::new(path)), shelf: "game".into(), kind: Kind::Fixed(name.to_string()) });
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

/// The group and shelf of a note at `rel` (its path below the source's folder, with `/` between the parts).
/// None: not a note for the map (a skill in the Knowledge vault).
pub fn group_of(source: &Source, rel: &str) -> Option<(String, String)> {
    let parts: Vec<&str> = rel.split('/').collect();
    let folder = |i: usize| parts.get(i).filter(|_| parts.len() > i + 1).copied();
    let roblox = |sec: Option<&str>| sec.map(section_name).unwrap_or_else(|| "Roblox".to_string());
    match &source.kind {
        Kind::Fixed(name) => Some((name.clone(), source.shelf.clone())),
        Kind::Vault => Some(match (folder(0), folder(1)) {
            (Some("Roblox"), sec) => (roblox(sec), "vault".into()),
            (Some("Fridae"), Some("Team")) => ("Fridae team".into(), "team".into()),
            (Some("Fridae"), Some("Data")) => ("Fridae data".into(), "vault".into()),
            _ => ("Fridae guides".into(), "guides".into()),
        }),
        Kind::Knowledge => match (folder(0), folder(1)) {
            (Some("Skills"), _) => None,
            (Some("Roblox"), sec) => Some((roblox(sec), "vault".into())),
            (Some(top), _) => Some((top.to_string(), "vault".into())),
            (None, _) => Some(("Knowledge".into(), "vault".into())),
        },
    }
}

/// Every Markdown file below `dir`, as (path, path below `root` with `/`), never through a link and leaving out
/// hidden files and folders (the note apps' settings, a trash folder). At most MAX_DEPTH folders down, and
/// MAX_ENTRIES entries looked at in all (`budget` counts them down).
fn walk(root: &Path, dir: &Path, depth: usize, budget: &mut usize, out: &mut Vec<(PathBuf, String)>) {
    if depth > MAX_DEPTH {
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
            walk(root, &path, depth + 1, budget, out);
        } else if ft.is_file() && name.to_lowercase().ends_with(".md") {
            let rel = path.strip_prefix(root).unwrap_or(&path).iter().map(|s| s.to_string_lossy().to_string()).collect::<Vec<_>>().join("/");
            out.push((path, rel));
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
    group: String,
    shelf: String,
}

/// Every note in `sources`, in order. A note at the same place below two folders (the vault's Roblox guides and
/// the downloaded copy of them in Knowledge) is counted once, the first time.
fn found(sources: &[Source]) -> Vec<Found> {
    let mut out = Vec::new();
    let mut seen_rel: HashSet<String> = HashSet::new();
    for (k, s) in sources.iter().enumerate() {
        let (mut files, mut budget) = (Vec::new(), MAX_ENTRIES);
        walk(&s.root, &s.root, 0, &mut budget, &mut files);
        let shared = matches!(s.kind, Kind::Vault | Kind::Knowledge);
        for (path, rel) in files {
            if shared && !seen_rel.insert(rel.to_lowercase()) {
                continue;
            }
            let Some((group, shelf)) = group_of(s, &rel) else { continue };
            let title = path.file_stem().map(|t| t.to_string_lossy().to_string()).unwrap_or_default();
            let rel = rel.to_lowercase();
            let rel = rel.strip_suffix(".md").unwrap_or(&rel).to_string();
            out.push(Found { path, rel, source: k, title, group, shelf });
        }
    }
    out
}

/// The notes' signature: every folder, then each note's path, size and time of change. The same signature means
/// the same map.
fn signature(sources: &[Source], notes: &[Found]) -> u64 {
    let mut h = DefaultHasher::new();
    for s in sources {
        s.root.hash(&mut h);
        format!("{:?}", s.kind).hash(&mut h);
    }
    for n in notes {
        n.path.hash(&mut h);
        n.group.hash(&mut h);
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
fn build(notes: &[Found]) -> (Value, HashMap<String, Value>) {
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
    let notes: Vec<Value> = notes
        .iter()
        .enumerate()
        .map(|(i, n)| json!({"id": i, "title": n.title, "group": n.group, "shelf": n.shelf, "path": n.path.display().to_string()}))
        .collect();
    (json!({"notes": notes, "links": links}), targets)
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
        (cache.value, cache.targets) = build(&notes);
        cache.sig = Some(sig);
        cache.builds += 1;
    }
    cache.value.clone()
}

static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

fn cache() -> std::sync::MutexGuard<'static, Option<Cache>> {
    CACHE.lock().unwrap_or_else(|e| e.into_inner())
}

/// GET /api/knowledge-graph. The folders are walked, and a changed map made, without holding the kept map, so a
/// slow disk never holds up another call.
pub fn graph() -> Value {
    let sources = sources();
    let (notes, sig) = look(&sources);
    if let Some(c) = cache().as_ref().filter(|c| c.sig == Some(sig)) {
        return c.value.clone();
    }
    let (value, targets) = build(&notes);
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
    fn groups_come_from_sections_and_folders() {
        let vault = Source { root: PathBuf::from("/v"), shelf: "vault".into(), kind: Kind::Vault };
        let g = |rel: &str| group_of(&vault, rel);
        assert_eq!(g("Roblox/05 UI and UX/Menus/Menu Motion.md"), Some(("UI and UX".into(), "vault".into())));
        assert_eq!(g("Roblox/22 Anti-Exploit and Security/X.md"), Some(("Anti-Exploit and Security".into(), "vault".into())));
        assert_eq!(g("Roblox/00 Start Here.md"), Some(("Roblox".into(), "vault".into())));
        assert_eq!(g("Fridae/Guides/Saving.md"), Some(("Fridae guides".into(), "guides".into())));
        assert_eq!(g("Fridae/Team/designer.md"), Some(("Fridae team".into(), "team".into())));
        assert_eq!(g("Start Here.md"), Some(("Fridae guides".into(), "guides".into())));
        let know = Source { root: PathBuf::from("/k"), shelf: "vault".into(), kind: Kind::Knowledge };
        assert_eq!(group_of(&know, "Roblox/08 Animation/Rigs.md"), Some(("Animation".into(), "vault".into())));
        assert_eq!(group_of(&know, "Skills/deploy/SKILL.md"), None, "a skill is not a note");
        assert_eq!(group_of(&know, "Ideas/Shop.md"), Some(("Ideas".into(), "vault".into())));
        let mine = Source { root: PathBuf::from("/n"), shelf: "yours".into(), kind: Kind::Fixed("Your notes".into()) };
        assert_eq!(group_of(&mine, "a/b.md"), Some(("Your notes".into(), "yours".into())));
        let game = Source { root: PathBuf::from("/g"), shelf: "game".into(), kind: Kind::Fixed("Obby Rush".into()) };
        assert_eq!(group_of(&game, "Lava.md"), Some(("Obby Rush".into(), "game".into())));
        assert_eq!(section_name("05 UI and UX"), "UI and UX");
        assert_eq!(section_name("Ideas"), "Ideas");
        assert_eq!(section_name("2026"), "2026");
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
        assert_eq!(groups, vec!["Animation", "Animation", "Your notes"]);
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
}
