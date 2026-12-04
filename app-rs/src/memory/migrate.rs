//! Loss-free idempotent migration from legacy Knowledge/Vault/Notepad stores into unified memory.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::Once,
};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{MemoryEntry, MemoryKind, MemoryStore, clean_legacy_content, clip_bytes, clip_chars, local_node_id, now_ms};
use crate::{categories, paths::{self, PATHS}, projects, remote_common};

const MARKER_FILE: &str = "migration.json";

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct MigrationReport {
    pub migrated: usize,
    pub skipped_stock: usize,
    pub skipped_unsafe: usize,
}

/// Runs unified memory migration once per app startup (safe and idempotent).
pub fn ensure_migrated() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let store = MemoryStore::shared();
        if store.dir().join(MARKER_FILE).is_file() {
            return;
        }
        let priv_dir = paths::private_dir();
        let proj_paths = projects::saved_paths();
        let routines_file = paths::work("routines").join("routines.json");
        let _ = migrate_from(store, &PATHS.home, &priv_dir, &proj_paths, Some(&routines_file));
    });
}

fn sha256_file(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    let mut h = Sha256::new();
    h.update(&bytes);
    Some(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn recorded_hashes(know: &Path) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for name in ["shipped.json", "base.json"] {
        let p = know.join(categories::STATE).join(name);
        let Ok(raw) = fs::read_to_string(&p) else { continue };
        let Ok(v) = serde_json::from_str::<Value>(&raw) else { continue };
        for (rel, sha) in v["files"].as_object().into_iter().flatten() {
            if let Some(s) = sha.as_str() {
                out.entry(rel.replace('\\', "/")).or_default().push(s.to_ascii_lowercase());
            }
        }
    }
    out
}

fn read_games_map(know: &Path) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let p = know.join(categories::STATE).join("games.json");
    let Ok(raw) = fs::read_to_string(p) else { return map };
    let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(&raw) else { return map };
    for (k, v) in obj {
        if let Some(folder) = v.as_str().filter(|s| !s.is_empty()) {
            map.insert(folder.to_string(), k);
        }
    }
    map
}

fn push_entry(
    store: &MemoryStore,
    report: &mut MigrationReport,
    id: &str,
    kind: MemoryKind,
    title: &str,
    raw_content: &str,
    project: Option<&str>,
    tags: Vec<String>,
    source: &str,
) {
    if raw_content.trim().is_empty() {
        return;
    }
    let Some(clean) = clean_legacy_content(raw_content) else {
        report.skipped_unsafe += 1;
        return;
    };
    let entry = MemoryEntry {
        id: id.to_string(),
        kind,
        title: clip_chars(title, super::MAX_TITLE_CHARS),
        content: clip_bytes(clean.trim_end(), super::MAX_CONTENT_BYTES),
        project: project.map(categories::path_key),
        tags,
        source: source.into(),
        hlc_ms: 0,
        hlc_seq: 0,
        node_id: local_node_id(),
        deleted: false,
    };
    if store.insert_if_absent(entry).unwrap_or(false) {
        report.migrated += 1;
    }
}

fn title_from_md(path: &Path, content: &str) -> String {
    content
        .lines()
        .find_map(|l| l.trim().strip_prefix("# ").map(str::trim))
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| path.file_stem().and_then(|s| s.to_str()).unwrap_or("Note").to_string())
}

fn walk_knowledge_notes(
    dir: &Path,
    know: &Path,
    recorded: &BTreeMap<String, Vec<String>>,
    games_by_folder: &BTreeMap<String, String>,
    store: &MemoryStore,
    report: &mut MigrationReport,
    depth: usize,
) {
    if depth > 6 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name.starts_with('_') {
            continue;
        }
        let Ok(ft) = entry.file_type() else { continue };
        let path = entry.path();
        if ft.is_dir() {
            walk_knowledge_notes(&path, know, recorded, games_by_folder, store, report, depth + 1);
            continue;
        }
        if !ft.is_file() || !name.ends_with(".md") {
            continue;
        }
        let rel = path.strip_prefix(know).unwrap_or(&path).to_string_lossy().replace('\\', "/");
        if rel == "About you.md" || rel == "House rules.md" {
            continue;
        }
        // Per-game notes under Roblox/Games/<Game>/
        if let Some(rest) = rel.strip_prefix("Roblox/Games/") {
            let mut parts = rest.splitn(2, '/');
            let folder = parts.next().unwrap_or("");
            let file_rel = parts.next().unwrap_or(&name);
            let proj_ref = games_by_folder.get(folder).map(String::as_str).unwrap_or(folder);
            let Ok(content) = fs::read_to_string(&path) else { continue };
            if name == "House rules.md" {
                let id = super::project_rule_id(proj_ref);
                push_entry(store, report, &id, MemoryKind::Rule, &format!("{folder} House rules"), &content, Some(proj_ref), vec!["roblox".into(), "rules".into()], "migrated:game-rules");
            } else {
                let id = format!("note/roblox-game/{folder}/{file_rel}");
                let title = title_from_md(&path, &content);
                push_entry(store, report, &id, MemoryKind::Note, &title, &content, Some(proj_ref), vec!["roblox".into(), folder.into()], "migrated:game-note");
            }
            continue;
        }
        // Check SHA-256 against shipped.json / base.json so stock untouched guides are NOT duplicated
        if let Some(stock_shas) = recorded.get(&rel) {
            let cur_sha = sha256_file(&path).unwrap_or_default().to_ascii_lowercase();
            if !cur_sha.is_empty() && stock_shas.contains(&cur_sha) {
                report.skipped_stock += 1;
                continue;
            }
        }
        let Ok(content) = fs::read_to_string(&path) else { continue };
        let title = title_from_md(&path, &content);
        let category_tag = rel.split('/').next().unwrap_or("note").to_string();
        let id = format!("note/knowledge/{rel}");
        push_entry(store, report, &id, MemoryKind::Note, &title, &content, None, vec![category_tag], "migrated:vault");
    }
}

fn migrate_project_dir_notes(project: &str, store: &MemoryStore, report: &mut MigrationReport) {
    let notes_dir = Path::new(project).join(".fridae").join("notes");
    let Ok(rd) = fs::read_dir(&notes_dir) else { return };
    let proj_name = Path::new(project).file_name().and_then(|s| s.to_str()).unwrap_or("Project");
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.ends_with(".md") || name.starts_with('.') {
            continue;
        }
        let p = entry.path();
        if !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let Ok(content) = fs::read_to_string(&p) else { continue };
        if name == "House rules.md" {
            let id = super::project_rule_id(project);
            push_entry(store, report, &id, MemoryKind::Rule, &format!("{proj_name} House rules"), &content, Some(project), vec!["rules".into()], "migrated:project-rules");
        } else {
            let id = super::normalize_or_hash_id("note/project", &format!("{}/{}", super::clean_project_key(project), name));
            let title = title_from_md(&p, &content);
            push_entry(store, report, &id, MemoryKind::Note, &title, &content, Some(project), vec![proj_name.into()], "migrated:project-note");
        }
    }
}

/// Loss-free migration from all legacy sources into `store`.
pub fn migrate_from(
    store: &MemoryStore,
    home: &Path,
    priv_dir: &Path,
    project_paths: &[String],
    routines_file: Option<&Path>,
) -> MigrationReport {
    let mut report = MigrationReport::default();
    let know = home.join("Knowledge");
    let old_notes = home.join("notes");

    // 1. About you.md (Knowledge first, legacy notes fallback)
    for p in [know.join("About you.md"), old_notes.join("About you.md")] {
        if fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_file()) {
            if let Ok(raw) = fs::read_to_string(&p) {
                push_entry(store, &mut report, "about/you", MemoryKind::About, "About you", &raw, None, vec!["profile".into()], "migrated:about");
            }
        }
    }

    // 2. Global House rules.md
    for p in [know.join("House rules.md"), old_notes.join("House rules.md")] {
        if fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_file()) {
            if let Ok(raw) = fs::read_to_string(&p) {
                push_entry(store, &mut report, "rule/global", MemoryKind::Rule, "House rules", &raw, None, vec!["rules".into()], "migrated:rules");
            }
        }
    }

    // 3. Knowledge tree (user notes + SHA-256-modified vault files + per-game Roblox notes)
    if know.is_dir() {
        let recorded = recorded_hashes(&know);
        let games = read_games_map(&know);
        walk_knowledge_notes(&know, &know, &recorded, &games, store, &mut report, 0);
    }

    // 4. Legacy <home>/notes/*.md
    if old_notes.is_dir() {
        if let Ok(rd) = fs::read_dir(&old_notes) {
            for entry in rd.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if !name.ends_with(".md") || name.starts_with('.') || name == "About you.md" || name == "House rules.md" {
                    continue;
                }
                if entry.file_type().is_ok_and(|t| t.is_file()) {
                    if let Ok(content) = fs::read_to_string(entry.path()) {
                        let id = format!("note/legacy/{name}");
                        let title = title_from_md(&entry.path(), &content);
                        push_entry(store, &mut report, &id, MemoryKind::Note, &title, &content, None, vec!["legacy".into()], "migrated:notes");
                    }
                }
            }
        }
    }

    // 5. Per-project .fridae/notes/
    let mut seen_projects = BTreeSet::new();
    for p in project_paths {
        if seen_projects.insert(categories::path_key(p)) {
            migrate_project_dir_notes(p, store, &mut report);
        }
    }

    // 6. Server-agent notepads and reflections
    let sa_path = priv_dir.join("server-agents.json");
    if let Ok(raw) = fs::read_to_string(&sa_path) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            if let Some(arr) = v["agents"].as_array().or_else(|| v.as_array()) {
                for a in arr {
                    let aid = a["id"].as_str().unwrap_or("agent");
                    let aname = a["name"].as_str().unwrap_or(aid);
                    if let Some(np) = a["notepad"].as_object() {
                        for (k, val) in np {
                            if let Some(text) = val.as_str() {
                                let id = format!("reflection/agent/{aid}/{k}");
                                push_entry(store, &mut report, &id, MemoryKind::Reflection, &format!("{aname}: {k}"), text, None, vec!["agent".into(), aname.into()], "migrated:agent-notepad");
                            }
                        }
                    }
                    if let Some(refs) = a["reflections"].as_array() {
                        for (idx, val) in refs.iter().enumerate() {
                            if let Some(text) = val.as_str() {
                                let id = format!("reflection/agent/{aid}/reflection-{idx}");
                                push_entry(store, &mut report, &id, MemoryKind::Reflection, &format!("{aname} reflection"), text, None, vec!["agent".into(), "reflection".into()], "migrated:agent-reflection");
                            }
                        }
                    }
                }
            }
        }
    }

    // 7. Routine notepads
    let fallback_routines: PathBuf = priv_dir.join("routines.json");
    let r_path = routines_file.unwrap_or(&fallback_routines);
    if let Ok(raw) = fs::read_to_string(r_path) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            if let Some(arr) = v["routines"].as_array().or_else(|| v.as_array()) {
                for r in arr {
                    let rid = r["id"].as_str().unwrap_or("routine");
                    let rname = r["name"].as_str().unwrap_or(rid);
                    if let Some(np) = r["notepad"].as_object() {
                        for (k, val) in np {
                            if let Some(text) = val.as_str() {
                                let id = format!("reflection/routine/{rid}/{k}");
                                push_entry(store, &mut report, &id, MemoryKind::Reflection, &format!("{rname}: {k}"), text, None, vec!["routine".into(), rname.into()], "migrated:routine-notepad");
                            }
                        }
                    }
                }
            }
        }
    }

    let marker = json!({
        "version": 1,
        "completed_at": now_ms(),
        "migrated": report.migrated,
        "skipped_stock": report.skipped_stock,
        "skipped_unsafe": report.skipped_unsafe,
    });
    let _ = super::ensure_private_dir(store.dir());
    let _ = remote_common::write_private(
        &store.dir().join(MARKER_FILE),
        serde_json::to_string_pretty(&marker).unwrap_or_default().as_bytes(),
    );
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sha_hex(s: &str) -> String {
        let mut h = Sha256::new();
        h.update(s.as_bytes());
        h.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn vault_to_unified_memory_migration_preserves_all_user_data() {
        let tmp = std::env::temp_dir().join(format!("fridae_mem_migrate_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let home = tmp.join("home");
        let priv_dir = tmp.join("private");
        let proj = tmp.join("proj-web");
        let routines_file = tmp.join("routines.json");
        let store_dir = priv_dir.join("memory");
        let know = home.join("Knowledge");

        fs::create_dir_all(know.join(".fridae-vault")).unwrap();
        fs::create_dir_all(know.join("Roblox/Games/Obby")).unwrap();
        fs::create_dir_all(know.join("Coding workflow/01 Rules")).unwrap();
        fs::create_dir_all(proj.join(".fridae/notes")).unwrap();
        fs::create_dir_all(&priv_dir).unwrap();

        // About you & House rules
        fs::write(know.join("About you.md"), "# About you\n\nI build multiplayer Roblox games.\n").unwrap();
        fs::write(know.join("House rules.md"), "# House rules\n\n- Keep functions concise.\n").unwrap();

        // Stock untouched file vs SHA-256 modified file vs brand-new user note
        let stock_body = "# Stock Guide\nOriginal unmodified content.\n";
        let mod_orig = "# Modified Stock\nOriginal v1.\n";
        let mod_edited = "# Modified Stock\nEdited by user with custom patterns.\n";
        fs::write(know.join("Coding workflow/01 Rules/Stock.md"), stock_body).unwrap();
        fs::write(know.join("Coding workflow/01 Rules/Edited.md"), mod_edited).unwrap();
        fs::write(know.join("Coding workflow/01 Rules/CustomNote.md"), "# Custom Note\nMy own takeaway.\n").unwrap();
        fs::write(
            know.join(".fridae-vault/shipped.json"),
            json!({
                "files": {
                    "Coding workflow/01 Rules/Stock.md": sha_hex(stock_body),
                    "Coding workflow/01 Rules/Edited.md": sha_hex(mod_orig),
                }
            })
            .to_string(),
        )
        .unwrap();

        // Roblox game rules & notes + regular project rules & notes
        fs::write(
            know.join(".fridae-vault/games.json"),
            json!({ categories::path_key("/work/Obby"): "Obby" }).to_string(),
        )
        .unwrap();
        fs::write(know.join("Roblox/Games/Obby/House rules.md"), "- Amber lanterns everywhere.\n").unwrap();
        fs::write(know.join("Roblox/Games/Obby/Physics.md"), "# Physics\nKeep server authoritative.\n").unwrap();
        fs::write(proj.join(".fridae/notes/House rules.md"), "- Use strict TypeScript.\n").unwrap();
        fs::write(proj.join(".fridae/notes/Deploy.md"), "# Deploy\nSmoke test port 4100.\n").unwrap();

        // Server agent notepad + reflections
        fs::write(
            priv_dir.join("server-agents.json"),
            json!({
                "agents": [{
                    "id": "bot-1",
                    "name": "Reviewer",
                    "notepad": { "ci_hint": "Always run clippy before commit" },
                    "reflections": ["Prefer smaller diffs when refactoring."]
                }]
            })
            .to_string(),
        )
        .unwrap();

        // Routine notepad
        fs::write(
            &routines_file,
            json!({
                "routines": [{
                    "id": "rt-1",
                    "name": "Nightly Watch",
                    "notepad": { "cursor": "last checked SHA abc123" }
                }]
            })
            .to_string(),
        )
        .unwrap();

        let store = MemoryStore::open(&store_dir);
        let proj_str = proj.to_string_lossy().to_string();
        let report = migrate_from(&store, &home, &priv_dir, &[proj_str.clone()], Some(&routines_file));

        assert_eq!(report.skipped_stock, 1, "unmodified stock guide must not be duplicated into user memory");
        assert!(store.get("about/you").is_some_and(|e| e.content.contains("multiplayer Roblox games")));
        assert!(store.get("rule/global").is_some_and(|e| e.content.contains("Keep functions concise")));
        assert!(store.get(&super::super::project_rule_id("/work/Obby")).is_some_and(|e| e.content.contains("Amber lanterns")));
        assert!(store.get(&super::super::project_rule_id(&proj_str)).is_some_and(|e| e.content.contains("strict TypeScript")));
        assert!(store.get("note/knowledge/Coding workflow/01 Rules/Edited.md").is_some());
        assert!(store.get("note/knowledge/Coding workflow/01 Rules/CustomNote.md").is_some());
        assert!(store.get("note/knowledge/Coding workflow/01 Rules/Stock.md").is_none());
        assert!(store.get("note/roblox-game/Obby/Physics.md").is_some());
        let proj_note_id = super::super::normalize_or_hash_id(
            "note/project",
            &format!("{}/Deploy.md", super::super::clean_project_key(&proj_str)),
        );
        assert!(store.get(&proj_note_id).is_some());
        assert!(store.get("reflection/agent/bot-1/ci_hint").is_some());
        assert!(store.get("reflection/agent/bot-1/reflection-0").is_some());
        assert!(store.get("reflection/routine/rt-1/cursor").is_some());

        // Reload from disk (`entries.json`) to verify every migrated ID passes `sanitize_id` and persists.
        let reloaded = MemoryStore::open(&store_dir);
        assert!(reloaded.get(&super::super::project_rule_id("/work/Obby")).is_some(), "Unix game rule must survive reload");
        assert!(reloaded.get(&super::super::project_rule_id(&proj_str)).is_some(), "Unix project rule must survive reload");
        assert!(reloaded.get(&proj_note_id).is_some(), "Unix project note must survive reload");

        // Idempotent second run preserves edits and creates zero duplicates
        let edited = store.upsert("about/you", MemoryKind::About, "About you", "Updated preference", None, vec![], "user").unwrap();
        assert_eq!(edited.content, "Updated preference");
        let second = migrate_from(&store, &home, &priv_dir, &[proj_str], Some(&routines_file));
        assert_eq!(second.migrated, 0);
        assert_eq!(store.get("about/you").unwrap().content, "Updated preference");

        let _ = fs::remove_dir_all(&tmp);
    }
}
