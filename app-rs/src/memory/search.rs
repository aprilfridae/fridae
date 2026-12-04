//! Single BM25 retrieval path across unified user memory and (for Roblox projects) bundled read-only guides.

use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::Path,
};

use serde_json::{Value, json};

use super::{MemoryEntry, MemoryStore};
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

fn collect_guides(dir: &Path, root: &Path, out: &mut Vec<Doc>, depth: usize) {
    if depth > 4 || out.len() >= 400 {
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
            collect_guides(&p, root, out, depth + 1);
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
    let live: Vec<MemoryEntry> = store.all_live();
    let proj_key = project.map(str::trim).filter(|s| !s.is_empty()).map(categories::path_key);

    let mut docs: Vec<Doc> = live
        .into_iter()
        .map(|e| build_doc(e.id, e.kind.as_str().into(), e.title, e.content, e.project, e.tags, false))
        .collect();

    if include_roblox_guides {
        if let Some(kit) = kit_dir {
            let bundled = kit.join("vault");
            if bundled.is_dir() {
                collect_guides(&bundled, &bundled, &mut docs, 0);
            }
        }
    }

    if docs.is_empty() {
        return Vec::new();
    }

    if q_terms.is_empty() {
        return docs
            .into_iter()
            .filter(|d| !d.readonly)
            .take(limit)
            .map(|d| SearchHit {
                id: d.id,
                kind: d.kind,
                title: d.title,
                snippet: snippet_of(&d.body, &[]),
                project: d.project,
                tags: d.tags,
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

    let mut scored = Vec::new();
    for doc in docs {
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
        scored.push(SearchHit {
            id: doc.id,
            kind: doc.kind,
            title: doc.title,
            snippet: snippet_of(&doc.body, &q_terms),
            project: doc.project,
            tags: doc.tags,
            readonly: doc.readonly,
            score,
        });
    }

    scored.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.id.cmp(&b.id)));
    scored.truncate(limit);
    scored
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::MemoryKind;

    #[test]
    fn bm25_searches_memory_and_optional_bundled_guides() {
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
}
