//! Single BM25 retrieval path across unified user memory and (for Roblox projects) bundled read-only guides.

use std::{
    cell::RefCell,
    fs,
    hash::Hasher,
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::UNIX_EPOCH,
};

use serde_json::{Value, json};

use super::MemoryStore;
use crate::{categories, store_util::{Fx, FxMap}};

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
    collapsed_body: String,
    /// Pre-lowercased `collapsed_body`, populated only when `collapsed_body.chars().count() > 240`.
    collapsed_lower: Option<String>,
    project: Option<String>,
    tags: Vec<String>,
    readonly: bool,
    len: f64,
}

impl Doc {
    fn to_hit(&self, terms: &[String], score: f64) -> SearchHit {
        SearchHit {
            id: self.id.clone(),
            kind: self.kind.clone(),
            title: self.title.clone(),
            snippet: snippet_from(&self.collapsed_body, self.collapsed_lower.as_deref(), terms),
            project: self.project.clone(),
            tags: self.tags.clone(),
            readonly: self.readonly,
            score,
        }
    }
}

fn for_each_token(text: &str, mut f: impl FnMut(&str)) {
    let mut cur = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            cur.push(ch.to_ascii_lowercase());
        } else if !ch.is_ascii() && ch.is_alphanumeric() {
            cur.extend(ch.to_lowercase());
        } else if !cur.is_empty() {
            if cur.len() >= 2 { f(&cur); }
            cur.clear();
        }
    }
    if cur.len() >= 2 { f(&cur); }
}

fn collapse_body(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    for line in body.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if !out.is_empty() { out.push(' '); }
        out.push_str(line);
    }
    out
}

fn snippet_from(collapsed: &str, collapsed_lower: Option<&str>, terms: &[String]) -> String {
    let Some(low) = collapsed_lower else { return collapsed.to_string() };
    let anchor = terms.iter().filter_map(|t| low.find(t)).min().unwrap_or(0);
    let target = anchor.saturating_sub(40);
    let start_byte = if collapsed.is_char_boundary(target) {
        target
    } else {
        collapsed.char_indices().map(|(i, _)| i).take_while(|&i| i <= target).last().unwrap_or(0)
    };
    let slice: String = collapsed[start_byte..].chars().take(240).collect();
    if start_byte > 0 { format!("...{slice}...") } else { format!("{slice}...") }
}

/// Tokenized document set with prebuilt inverted postings and prefix length sums.
struct Corpus {
    docs: Vec<Doc>,
    /// Inverted index: term -> sorted `Vec<(doc_idx, weighted_tf)>` (strictly ascending `doc_idx`).
    postings: FxMap<String, Vec<(u32, f64)>>,
    /// Prefix sums of `doc.len`: `len_prefix[k] = sum(docs[0..k].len)`.
    len_prefix: Vec<f64>,
}

struct CorpusBuilder {
    docs: Vec<Doc>,
    postings: FxMap<String, Vec<(u32, f64)>>,
    len_prefix: Vec<f64>,
    tf_scratch: FxMap<String, f64>,
}

impl CorpusBuilder {
    fn with_capacity(cap: usize) -> Self {
        let mut len_prefix = Vec::with_capacity(cap + 1);
        len_prefix.push(0.0);
        Self {
            docs: Vec::with_capacity(cap),
            postings: FxMap::default(),
            len_prefix,
            tf_scratch: FxMap::default(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        id: String,
        kind: String,
        title: String,
        body: String,
        project: Option<String>,
        tags: Vec<String>,
        readonly: bool,
    ) {
        let doc_idx = self.docs.len() as u32;
        let mut len: f64 = 0.0;
        let tf = &mut self.tf_scratch;
        tf.clear();
        let mut add_tok = |tok: &str, weight: f64| {
            if let Some(v) = tf.get_mut(tok) {
                *v += weight;
            } else {
                tf.insert(tok.to_string(), weight);
            }
            len += weight;
        };
        for_each_token(&title, |tok| add_tok(tok, 2.0));
        for tag in &tags {
            for_each_token(tag, |tok| add_tok(tok, 1.5));
        }
        for_each_token(&body, |tok| add_tok(tok, 1.0));

        for (term, weight) in tf.drain() {
            if let Some(list) = self.postings.get_mut(&term) {
                list.push((doc_idx, weight));
            } else {
                self.postings.insert(term, vec![(doc_idx, weight)]);
            }
        }

        let doc_len = len.max(1.0);
        let next_sum = self.len_prefix.last().copied().unwrap_or(0.0) + doc_len;
        self.len_prefix.push(next_sum);

        let collapsed_body = collapse_body(&body);
        let collapsed_lower = (collapsed_body.chars().count() > 240).then(|| collapsed_body.to_ascii_lowercase());
        self.docs.push(Doc { id, kind, title, collapsed_body, collapsed_lower, project, tags, readonly, len: doc_len });
    }

    fn finish(self) -> Corpus {
        Corpus {
            docs: self.docs,
            postings: self.postings,
            len_prefix: self.len_prefix,
        }
    }
}

/// One tokenized build of the store, reused until the store's next write. Building it means tokenizing
/// every memory entry, which used to happen on each search (tens of milliseconds with a few hundred notes).
struct Index {
    dir: PathBuf,
    rev: u64,
    corpus: Arc<Corpus>,
}

/// The most documents one search scores: the store's entries first, bundled guides for the rest.
const MAX_DOCS: usize = 400;

static INDEX: LazyLock<Mutex<Option<Index>>> = LazyLock::new(|| Mutex::new(None));
static INDEX_BUILDS: AtomicU64 = AtomicU64::new(0);

fn memory_corpus(store: &MemoryStore) -> Arc<Corpus> {
    let rev = store.revision();
    let dir = store.dir();
    {
        let guard = INDEX.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(index) = guard.as_ref()
            && index.rev == rev
            && index.dir == dir
        {
            return index.corpus.clone();
        }
    }
    let live = store.all_live();
    let mut builder = CorpusBuilder::with_capacity(live.len());
    for e in live {
        builder.push(e.id, e.kind.as_str().into(), e.title, e.content, e.project, e.tags, false);
    }
    INDEX_BUILDS.fetch_add(1, Ordering::Relaxed);
    let corpus = Arc::new(builder.finish());
    {
        let mut guard = INDEX.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(Index { dir: dir.to_path_buf(), rev, corpus: corpus.clone() });
    }
    corpus
}

#[cfg(test)]
fn index_builds() -> u64 {
    INDEX_BUILDS.load(Ordering::Relaxed)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct DirFingerprint {
    file_count: u32,
    dir_count: u32,
    hash_xor: u64,
    hash_sum: u64,
}

fn fingerprint_guides(dir: &Path, depth: usize, fp: &mut DirFingerprint) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let name = entry.file_name();
        let bytes = name.as_encoded_bytes();
        if bytes.starts_with(b".") {
            continue;
        }
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_dir() {
            fp.dir_count = fp.dir_count.wrapping_add(1);
            let mut h = Fx::default();
            h.write_u64(depth as u64);
            h.write(bytes);
            let hv = h.finish();
            fp.hash_xor ^= hv;
            fp.hash_sum = fp.hash_sum.wrapping_add(hv);
            fingerprint_guides(&entry.path(), depth + 1, fp);
        } else if ft.is_file() && bytes.ends_with(b".md") {
            let Ok(meta) = entry.metadata() else { continue };
            fp.file_count = fp.file_count.wrapping_add(1);
            let mtime_ns = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0);
            #[cfg(unix)]
            let ino = std::os::unix::fs::MetadataExt::ino(&meta);
            #[cfg(not(unix))]
            let ino = 0u64;
            let mut h = Fx::default();
            h.write_u64(depth as u64);
            h.write(bytes);
            h.write_u64(mtime_ns);
            h.write_u64(meta.len());
            h.write_u64(ino);
            let hv = h.finish();
            fp.hash_xor ^= hv;
            fp.hash_sum = fp.hash_sum.wrapping_add(hv);
        }
    }
}

struct CachedGuides {
    dir: PathBuf,
    fp: DirFingerprint,
    watch: Option<crate::store_util::DirNotify>,
    corpus: Arc<Corpus>,
}

fn arm_guides_watch_rec(dir: &Path, depth: usize, watch: &crate::store_util::DirNotify) -> bool {
    if depth > 4 || !watch.add_dir(dir) {
        return false;
    }
    let Ok(rd) = fs::read_dir(dir) else { return true };
    for entry in rd.flatten() {
        let name = entry.file_name();
        if name.as_encoded_bytes().starts_with(b".") {
            continue;
        }
        if entry.file_type().is_ok_and(|ft| ft.is_dir())
            && !arm_guides_watch_rec(&entry.path(), depth + 1, watch)
        {
            return false;
        }
    }
    true
}

fn arm_guides_watch(dir: &Path) -> Option<crate::store_util::DirNotify> {
    let w = crate::store_util::DirNotify::new()?;
    arm_guides_watch_rec(dir, 0, &w).then_some(w)
}

const MAX_GUIDES_CACHE: usize = 8;
static GUIDES_CACHE: LazyLock<Mutex<Vec<CachedGuides>>> = LazyLock::new(|| Mutex::new(Vec::new()));

fn collect_guides(dir: &Path, root: &Path, out: &mut CorpusBuilder, depth: usize, limit: usize) {
    if depth > 4 || out.docs.len() >= limit {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        if out.docs.len() >= limit {
            return;
        }
        let name_os = entry.file_name();
        let name_bytes = name_os.as_encoded_bytes();
        if name_bytes.starts_with(b".") {
            continue;
        }
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_dir() {
            collect_guides(&entry.path(), root, out, depth + 1, limit);
        } else if ft.is_file() && name_bytes.ends_with(b".md") {
            let p = entry.path();
            if let Ok(content) = fs::read_to_string(&p) {
                let name = name_os.to_string_lossy();
                let rel = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                let title = content
                    .lines()
                    .find_map(|l| l.trim().strip_prefix("# ").map(str::trim))
                    .unwrap_or_else(|| name.trim_end_matches(".md"))
                    .to_string();
                out.push(
                    format!("guide/{rel}"),
                    "guide".into(),
                    title,
                    content,
                    None,
                    vec!["roblox".into(), "guide".into()],
                    true,
                );
            }
        }
    }
}

fn guides_corpus(bundled: &Path) -> Arc<Corpus> {
    {
        let guard = GUIDES_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hit) = guard.iter().find(|c| c.dir == bundled)
            && hit.watch.as_ref().is_some_and(|w| !w.poll_dirty())
        {
            return hit.corpus.clone();
        }
    }
    let mut fp = DirFingerprint::default();
    fingerprint_guides(bundled, 0, &mut fp);
    {
        let mut guard = GUIDES_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hit) = guard.iter_mut().find(|c| c.dir == bundled && c.fp == fp) {
            if hit.watch.is_none() {
                hit.watch = arm_guides_watch(bundled);
            }
            return hit.corpus.clone();
        }
    }
    let mut builder = CorpusBuilder::with_capacity((fp.file_count as usize).min(MAX_DOCS));
    collect_guides(bundled, bundled, &mut builder, 0, MAX_DOCS);
    let corpus = Arc::new(builder.finish());
    let watch = arm_guides_watch(bundled);
    {
        let mut guard = GUIDES_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(slot) = guard.iter_mut().find(|c| c.dir == bundled) {
            slot.fp = fp;
            slot.watch = watch;
            slot.corpus = corpus.clone();
        } else {
            if guard.len() >= MAX_GUIDES_CACHE {
                guard.remove(0);
            }
            guard.push(CachedGuides {
                dir: bundled.to_path_buf(),
                fp,
                watch,
                corpus: corpus.clone(),
            });
        }
    }
    corpus
}

thread_local! {
    static SCORE_SCRATCH: RefCell<(Vec<f64>, Vec<usize>)> = const { RefCell::new((Vec::new(), Vec::new())) };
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
    let mut q_terms: Vec<String> = Vec::new();
    for_each_token(query, |tok| {
        if !q_terms.iter().any(|existing| existing == tok) {
            q_terms.push(tok.to_string());
        }
    });

    let live = memory_corpus(store);
    let live_len = live.docs.len();
    if limit == 0 {
        return Vec::new();
    }
    if q_terms.is_empty() {
        return live.docs.iter().take(limit).map(|d| d.to_hit(&[], 1.0)).collect();
    }

    let proj_key = project.map(str::trim).filter(|s| !s.is_empty()).map(categories::path_key);
    let guide_cap = MAX_DOCS.saturating_sub(live_len);
    let guides = if include_roblox_guides && guide_cap > 0 {
        kit_dir
            .map(|kit| kit.join("vault"))
            .filter(|b| b.is_dir())
            .map(|b| guides_corpus(&b))
    } else {
        None
    };
    let guides_used = guides.as_ref().map_or(0, |g| g.docs.len().min(guide_cap));
    let total_docs = live_len + guides_used;
    if total_docs == 0 {
        return Vec::new();
    }

    let n = total_docs as f64;
    let total_len = live.len_prefix[live_len] + guides.as_ref().map_or(0.0, |g| g.len_prefix[guides_used]);
    let avg_dl = (total_len / n).max(1.0);
    let k1 = 1.2;
    let b = 0.75;
    let k1_p1 = k1 + 1.0;

    let guides_ref = guides.as_deref();
    let doc_at = |idx: usize| -> &Doc {
        if idx < live_len {
            &live.docs[idx]
        } else {
            &guides_ref.expect("guides present for guide index").docs[idx - live_len]
        }
    };

    let mut scored: Vec<(usize, f64)> = SCORE_SCRATCH.with(|cell| {
        let mut guard = cell.borrow_mut();
        let (scores, touched) = &mut *guard;
        if scores.len() < total_docs {
            scores.resize(total_docs, 0.0);
        }
        touched.clear();

        for term in &q_terms {
            let live_slice: &[(u32, f64)] = live.postings.get(term.as_str()).map_or(&[], Vec::as_slice);
            let guide_slice: &[(u32, f64)] = match guides_ref {
                Some(g) if guides_used > 0 => g.postings.get(term.as_str()).map_or(&[], |list| {
                    if guides_used >= g.docs.len() {
                        list.as_slice()
                    } else {
                        let end = list.partition_point(|&(idx, _)| (idx as usize) < guides_used);
                        &list[..end]
                    }
                }),
                _ => &[],
            };
            let doc_freq = (live_slice.len() + guide_slice.len()) as f64;
            if doc_freq <= 0.0 {
                continue;
            }
            let idf = ((n - doc_freq + 0.5) / (doc_freq + 0.5) + 1.0).ln().max(0.01);

            let mut score_slice = |slice: &[(u32, f64)], base: usize, docs: &[Doc]| {
                for &(doc_idx, tf) in slice {
                    let idx = base + doc_idx as usize;
                    let denom = tf + k1 * (1.0 - b + b * (docs[doc_idx as usize].len / avg_dl));
                    if scores[idx] == 0.0 { touched.push(idx); }
                    scores[idx] += idf * ((tf * k1_p1) / denom);
                }
            };
            score_slice(live_slice, 0, &live.docs);
            if let Some(g) = guides_ref {
                score_slice(guide_slice, live_len, &g.docs);
            }
        }

        let mut out = Vec::with_capacity(touched.len());
        for idx in touched.drain(..) {
            let mut score = scores[idx];
            scores[idx] = 0.0;
            if score <= 0.0 {
                continue;
            }
            if let Some(pk) = &proj_key {
                match doc_at(idx).project.as_deref() {
                    Some(ep) if ep == pk => score *= 1.35,
                    Some(_) => score *= 0.45,
                    None => {}
                }
            }
            out.push((idx, score));
        }
        out
    });

    let cmp = |a: &(usize, f64), b: &(usize, f64)| {
        b.1.total_cmp(&a.1).then_with(|| doc_at(a.0).id.cmp(&doc_at(b.0).id))
    };
    if scored.len() > limit {
        scored.select_nth_unstable_by(limit, cmp);
        scored.truncate(limit);
    }
    scored.sort_by(cmp);
    scored.into_iter().map(|(i, score)| doc_at(i).to_hit(&q_terms, score)).collect()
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

        // Editing a watched guide file invalidates DirNotify and surfaces new content immediately.
        fs::write(kit.join("vault/Roblox/Lighting/Atmosphere.md"), "# Lighting Guide\n\nUse ShadowSoftness and Future lighting.\n").unwrap();
        let updated = search(&store, Some(&kit), "ShadowSoftness Future", None, true, 10);
        assert_eq!(updated.len(), 1);
        assert!(updated[0].snippet.contains("ShadowSoftness"));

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
