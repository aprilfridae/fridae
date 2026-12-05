//! Single BM25 retrieval path across unified user memory and (for Roblox projects) bundled read-only guides.

use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::Path,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use serde_json::{Value, json};

use super::MemoryStore;
use crate::categories;

#[derive(Clone, Debug)]
pub struct SearchHit {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub snippet: String,
    pub project: Option<String>,
    pub tags: Vec<String>,
    pub readonly: bool,
    pub score: f64,
}

impl SearchHit {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "kind": self.kind,
            "title": self.title,
            "snippet": self.snippet,
            "project": self.project,
            "tags": self.tags,
            "readonly": self.readonly,
            "score": (self.score * 1000.0).round() / 1000.0,
        })
    }
}

struct Doc {
    id: String,
    kind: String,
    title: String,
    body: String,
    project: Option<String>,
    tags: Vec<String>,
    readonly: bool,
    tf: BTreeMap<String, f64>,
    len: f64,
}

fn tokenize(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                cur.push(lc);
            }
        } else if !cur.is_empty() {
            if cur.len() >= 2 {
                out.push(std::mem::take(&mut cur));
            } else {
                cur.clear();
            }
        }
    }
    if cur.len() >= 2 {
        out.push(cur);
    }
    out
}

fn build_doc(id: String, kind: String, title: String, body: String, project: Option<String>, tags: Vec<String>, readonly: bool) -> Doc {
    let mut tf = BTreeMap::new();
    let mut len: f64 = 0.0;
    for tok in tokenize(&title) {
        *tf.entry(tok).or_insert(0.0) += 2.0;
        len += 2.0;
    }
    for tag in &tags {
        for tok in tokenize(tag) {
            *tf.entry(tok).or_insert(0.0) += 1.5;
            len += 1.5;
        }
    }
    for tok in tokenize(&body) {
        *tf.entry(tok).or_insert(0.0) += 1.0;
        len += 1.0;
    }
    Doc { id, kind, title, body, project, tags, readonly, tf, len: len.max(1.0) }
}

/// One tokenized build of the store, reused until the store's next write. Building it means tokenizing
/// every memory entry, which used to happen on each search (tens of milliseconds with a few hundred notes).
struct Index {
    dir: std::path::PathBuf,
    rev: u64,
    docs: Arc<Vec<Doc>>,
}

/// The most documents one search scores: the store's entries first, bundled guides for the rest.
const MAX_DOCS: usize = 400;

static INDEX: LazyLock<Mutex<Option<Index>>> = LazyLock::new(|| Mutex::new(None));
static INDEX_BUILDS: AtomicU64 = AtomicU64::new(0);

fn memory_docs(store: &MemoryStore) -> Arc<Vec<Doc>> {
    let rev = store.revision();
    if let Some(index) = INDEX.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if index.rev == rev && index.dir == store.dir() {
            return index.docs.clone();
        }
    }
    let docs: Vec<Doc> = store
        .all_live()
        .into_iter()
        .map(|e| build_doc(e.id, e.kind.as_str().into(), e.title, e.content, e.project, e.tags, false))
        .collect();
    INDEX_BUILDS.fetch_add(1, Ordering::Relaxed);
    let docs = Arc::new(docs);
    *INDEX.lock().unwrap_or_else(|e| e.into_inner()) = Some(Index { dir: store.dir().to_path_buf(), rev, docs: docs.clone() });
    docs
}

#[cfg(test)]
fn index_builds() -> u64 {
    INDEX_BUILDS.load(Ordering::Relaxed)
}

fn snippet_of(body: &str, terms: &[String]) -> String {
    let collapsed = body.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= 240 {
        return collapsed;
    }
    let low = collapsed.to_ascii_lowercase();
    let anchor = terms.iter().filter_map(|t| low.find(t)).min().unwrap_or(0);
    let start_byte = collapsed
        .char_indices()
        .map(|(i, _)| i)
        .take_while(|&i| i <= anchor.saturating_sub(40))
        .last()
        .unwrap_or(0);
    let slice: String = collapsed[start_byte..].chars().take(240).collect();
    if start_byte > 0 { format!("...{slice}...") } else { format!("{slice}...") }
}

fn collect_guides(dir: &Path, root: &Path, out: &mut Vec<Doc>, depth: usize, limit: usize) {
    if depth > 4 || out.len() >= limit {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_dir() {
            collect_guides(&p, root, out, depth + 1, limit);
        } else if ft.is_file() && name.ends_with(".md") {
            if let Ok(content) = fs::read_to_string(&p) {
                let rel = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                let title = content
                    .lines()
                    .find_map(|l| l.trim().strip_prefix("# ").map(str::trim))
                    .unwrap_or_else(|| name.trim_end_matches(".md"))
                    .to_string();
                out.push(build_doc(
                    format!("guide/{rel}"),
                    "guide".into(),
                    title,
                    content,
                    None,
                    vec!["roblox".into(), "guide".into()],
                    true,
                ));
            }
        }
    }
}

/// Searches all unified memory entries (plus bundled `<kit>/vault` read-only guides when
/// `include_roblox_guides` is true) using BM25 + project affinity weighting.
pub fn search(
    store: &MemoryStore,
    kit_dir: Option<&Path>,
    query: &str,
    project: Option<&str>,
    include_roblox_guides: bool,
    limit: usize,
) -> Vec<SearchHit> {
    let q_terms: Vec<String> = {
        let mut seen = HashSet::new();
        tokenize(query).into_iter().filter(|t| seen.insert(t.clone())).collect()
    };
    let live = memory_docs(store);
    let proj_key = project.map(str::trim).filter(|s| !s.is_empty()).map(categories::path_key);

    let mut guides: Vec<Doc> = Vec::new();
    if include_roblox_guides {
        if let Some(kit) = kit_dir {
            let bundled = kit.join("vault");
            if bundled.is_dir() {
                // Keep the old ceiling on the whole document set: the guides only take the room the
                // store's own entries leave under `MAX_DOCS`, so a large store cannot make search read
                // every guide file.
                collect_guides(&bundled, &bundled, &mut guides, 0, MAX_DOCS.saturating_sub(live.len()));
            }
        }
    }
    let docs: Vec<&Doc> = live.iter().chain(guides.iter()).collect();

    if docs.is_empty() {
        return Vec::new();
    }

    if q_terms.is_empty() {
        return docs
            .into_iter()
            .filter(|d| !d.readonly)
            .take(limit)
            .map(|d| SearchHit {
                id: d.id.clone(),
                kind: d.kind.clone(),
                title: d.title.clone(),
                snippet: snippet_of(&d.body, &[]),
                project: d.project.clone(),
                tags: d.tags.clone(),
                readonly: d.readonly,
                score: 1.0,
            })
            .collect();
    }

    let n = docs.len() as f64;
    let avg_dl = (docs.iter().map(|d| d.len).sum::<f64>() / n).max(1.0);
    let k1 = 1.2;
    let b = 0.75;

    let mut df: BTreeMap<&str, f64> = BTreeMap::new();
    for term in &q_terms {
        let count = docs.iter().filter(|d| d.tf.contains_key(term.as_str())).count() as f64;
        df.insert(term.as_str(), count);
    }

    let mut scored: Vec<(usize, f64)> = Vec::new();
    for (i, doc) in docs.iter().enumerate() {
        let mut score = 0.0;
        for term in &q_terms {
            let tf = *doc.tf.get(term.as_str()).unwrap_or(&0.0);
            if tf <= 0.0 {
                continue;
            }
            let doc_freq = *df.get(term.as_str()).unwrap_or(&0.0);
            let idf = ((n - doc_freq + 0.5) / (doc_freq + 0.5) + 1.0).ln().max(0.01);
            let denom = tf + k1 * (1.0 - b + b * (doc.len / avg_dl));
            score += idf * ((tf * (k1 + 1.0)) / denom);
        }
        if score <= 0.0 {
            continue;
        }
        if let Some(pk) = &proj_key {
            match doc.project.as_deref() {
                Some(ep) if ep == pk => score *= 1.35,
                Some(_) => score *= 0.45,
                None => {}
            }
        }
        scored.push((i, score));
    }

    scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| docs[a.0].id.cmp(&docs[b.0].id)));
    scored.truncate(limit);
    scored
        .into_iter()
        .map(|(i, score)| {
            let doc = docs[i];
            SearchHit {
                id: doc.id.clone(),
                kind: doc.kind.clone(),
                title: doc.title.clone(),
                snippet: snippet_of(&doc.body, &q_terms),
                project: doc.project.clone(),
                tags: doc.tags.clone(),
                readonly: doc.readonly,
                score,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::MemoryKind;

    /// The index cache is one process-wide slot, so tests that search must not run side by side.
    static SERIAL: Mutex<()> = Mutex::new(());

    #[test]
    fn bm25_searches_memory_and_optional_bundled_guides() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("fridae_mem_search_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let store = MemoryStore::open(&tmp.join("mem"));
        let kit = tmp.join("kit");
        fs::create_dir_all(kit.join("vault/Roblox/Lighting")).unwrap();
        fs::write(kit.join("vault/Roblox/Lighting/Atmosphere.md"), "# Atmosphere Guide\nConfigure FogEnd and ColorShift_Top.\n").unwrap();

        store.upsert("note/p1", MemoryKind::Note, "Server loop", "Run Heartbeat throttled checks", Some("/work/obby"), vec!["roblox".into()], "user").unwrap();
        store.upsert("note/p2", MemoryKind::Note, "Other loop", "Heartbeat on different project", Some("/work/other"), vec![], "user").unwrap();

        let hits = search(&store, Some(&kit), "Heartbeat", Some("/work/obby"), false, 10);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].id, "note/p1", "matching project affinity must rank higher");

        let no_guides = search(&store, Some(&kit), "Atmosphere FogEnd", None, false, 10);
        assert!(no_guides.is_empty(), "non-Roblox searches exclude bundled guides");

        let with_guides = search(&store, Some(&kit), "Atmosphere FogEnd", None, true, 10);
        assert_eq!(with_guides.len(), 1);
        assert!(with_guides[0].readonly);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn the_index_is_rebuilt_only_when_the_store_changes() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("fridae_mem_index_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let store = MemoryStore::open(&tmp.join("mem"));
        store.upsert("note/a", MemoryKind::Note, "Alpha", "alpha body about loops", None, vec![], "test").unwrap();

        let before = index_builds();
        let first = search(&store, None, "alpha", None, false, 5);
        assert_eq!(first.len(), 1);
        let built = index_builds();
        assert_eq!(built, before + 1, "the first search builds the index");

        let second = search(&store, None, "alpha", None, false, 5);
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].id, first[0].id);
        assert_eq!(index_builds(), built, "an unchanged store reuses the index");

        store.upsert("note/b", MemoryKind::Note, "Beta", "alpha again", None, vec![], "test").unwrap();
        assert_eq!(search(&store, None, "alpha", None, false, 5).len(), 2);
        assert_eq!(index_builds(), built + 1, "a write rebuilds it once");

        let _ = fs::remove_dir_all(&tmp);
    }
}
