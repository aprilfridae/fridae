//! Code maps are built only by explicit tool or CLI requests. Overview may read an
//! existing snapshot. File mentions use a separate bounded directory listing.

use crate::prelude::*;

/// Where every project's map lives: beside the knowledge index's folder.
pub fn root() -> PathBuf {
    #[cfg(test)]
    return paths::test_dir("codemap");
    #[allow(unreachable_code)]
    crate::rag::dir().parent().map(Path::to_path_buf).unwrap_or_default().join("codemap")
}

/// A project's path as one key: no trailing separator; on a disk that ignores case, in one case.
fn key(project: &str) -> String {
    // on Windows "C:/Games/Obby" and "C:\Games\Obby" are one folder, and so one map
    let p = project.trim().trim_end_matches(['/', '\\']);
    let p = if cfg!(windows) { p.replace('/', "\\") } else { p.to_string() };
    if paths::case_blind() { p.to_lowercase() } else { p }
}

/// 64-bit FNV-1a: a short, stable folder name for a project's path.
fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// The project's own map folder.
pub fn dir(project: &str) -> PathBuf {
    root().join(format!("{:016x}", fnv1a(&key(project))))
}

/// Only a folder on this computer gets a map (a project on another computer, or none, does not).
fn mappable(project: &str) -> bool {
    let p = project.trim();
    !p.is_empty() && paths::on_local_disk(p) && Path::new(p).is_dir()
}

fn read(path: &Path) -> Value {
    fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null)
}

/// Show the last snapshot, even when the project is too large to map again.
pub fn view(project: &str) -> Value {
    if !mappable(project) {
        return json!({"none": true, "files": [], "links": []});
    }
    let d = dir(project);
    let state = read(&d.join("state.json"));
    let files = read(&d.join("files.json"));
    json!({
        "state": state, "building": false,
        "files": files.get("files").cloned().unwrap_or(json!([])),
        "links": files.get("links").cloned().unwrap_or(json!([])),
        "total_files": files["total_files"],
    })
}

/// Folders a file list never goes into: version control, installed packages, build output, caches and editors' own.
const SKIP_DIRS: &[&str] = &[
    ".git", ".hg", ".svn", "node_modules", "target", ".venv", "venv", "__pycache__", ".mypy_cache", ".pytest_cache",
    ".ruff_cache", "dist", "build", ".next", ".nuxt", ".cache", ".parcel-cache", ".turbo", ".gradle", ".idea", ".vscode",
    "Pods", "DerivedData", ".fridae", ".claude", ".DS_Store", "vendor", "obj", "bin", "Library", "Intermediate", "Saved",
    "coverage", "out", "build-out", "_internal",
];

fn is_secret_file(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    low == ".env"
        || low.starts_with(".env.")
        || matches!(low.as_str(), ".npmrc" | ".netrc" | ".pypirc")
        || low.ends_with(".pem")
        || low.ends_with(".key")
}
/// How far down a file list goes, how many entries it looks at, and how many files it gives at most.
const LIST_DEPTH: usize = 12;
const LIST_LOOKED: usize = 40_000;
pub const LIST_MOST: usize = 5000;

/// The message box's `@` list (`/api/mentions`): the project's files as paths inside it ("src/main.rs", always with
/// "/"), shallow ones first, each folder's in name order. Folders in `SKIP_DIRS`, hidden folders and links are left
/// out; at most `most` files, and the walk stops after `LIST_LOOKED` entries, so a huge folder still answers at once.
pub fn files(project: &str, most: usize) -> Vec<String> {
    let root = Path::new(project.trim());
    if !mappable(project) {
        return Vec::new();
    }
    let (mut out, mut looked) = (Vec::new(), 0usize);
    // breadth first: a capped list keeps the files near the top of the project
    let mut level: Vec<(PathBuf, String)> = vec![(root.to_path_buf(), String::new())];
    for _ in 0..=LIST_DEPTH {
        let mut next = Vec::new();
        for (dir, rel) in level {
            let Ok(read) = fs::read_dir(&dir) else { continue };
            let mut entries: Vec<_> = read.flatten().collect();
            entries.sort_by_key(|e| e.file_name());
            for e in entries {
                looked += 1;
                if looked > LIST_LOOKED || out.len() >= most {
                    return out;
                }
                let name = e.file_name().shown();
                let Ok(kind) = e.file_type() else { continue };
                let path = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
                if kind.is_symlink() || SKIP_DIRS.iter().any(|d| d.eq_ignore_ascii_case(&name)) {
                    continue;
                }
                if kind.is_dir() {
                    if !name.starts_with('.') {
                        next.push((e.path(), path));
                    }
                } else if kind.is_file() && !is_secret_file(&name) {
                    out.push(path);
                }
            }
        }
        if next.is_empty() {
            break;
        }
        level = next;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_list_skips_packages_and_build_output_and_stops_at_its_cap() {
        let project = paths::test_dir("codemap-files");
        let _ = std::fs::remove_dir_all(&project);
        for d in ["src/ui", "node_modules/pkg", ".git/objects", "target/debug", ".hidden"] {
            std::fs::create_dir_all(project.join(d)).unwrap();
        }
        for f in ["README.md", "src/main.rs", "src/ui/menu.tsx", "node_modules/pkg/index.js", ".git/HEAD", "target/debug/app", ".hidden/x", ".env", ".env.local", "cert.pem"] {
            std::fs::write(project.join(f), "x").unwrap();
        }
        let p = project.display().to_string();
        let all = files(&p, LIST_MOST);
        assert_eq!(all, vec!["README.md", "src/main.rs", "src/ui/menu.tsx"], "shallow first, packages, build output, hidden folders and secret files left out");
        assert_eq!(files(&p, 2).len(), 2, "capped");
        assert!(files("", 10).is_empty() && files("/no/such/folder/anywhere", 10).is_empty());
    }

    #[test]
    fn one_folder_per_project_outside_it() {
        let a = dir("/games/Skip Stone Lake");
        assert_eq!(a, dir("/games/Skip Stone Lake/"));
        assert_ne!(a, dir("/games/Other"));
        assert!(a.starts_with(root()));
        assert_eq!(a.file_name().unwrap().len(), 16);
        if paths::case_blind() {
            assert_eq!(a, dir("/GAMES/skip stone lake"));
        }
    }

    #[test]
    fn view_of_a_map_and_of_no_project() {
        assert_eq!(view("")["none"], true);
        assert_eq!(view("/no/such/folder/anywhere")["none"], true);
        let project = paths::test_dir("codemap-project");
        std::fs::create_dir_all(&project).unwrap();
        let p = project.display().to_string();
        let d = dir(&p);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("state.json"), json!({"ok": true, "built": crate::remote_common::unix_now()}).to_string()).unwrap();
        std::fs::write(d.join("files.json"), json!({"files": [{"id": "a.luau", "label": "a.luau"}], "links": [["a.luau", "b.luau", 2, "uses"]], "total_files": 2}).to_string()).unwrap();
        let v = view(&p);
        assert_eq!(v["state"]["ok"], true);
        assert_eq!(v["files"][0]["id"], "a.luau");
        assert_eq!(v["links"][0][3], "uses");
        assert_eq!(v["total_files"], 2);
        assert_eq!(v["building"], false, "a fresh map is not built again");
        std::fs::write(d.join("state.json"), json!({"ok": true, "built": 1}).to_string()).unwrap();
        assert_eq!(view(&p)["building"], false);
        assert_eq!(view(&p)["state"]["built"], 1);
    }

    #[test]
    fn overview_never_starts_a_build_for_an_unmapped_project() {
        let project = paths::test_dir("codemap-absent").join(paths::random_hex(1));
        std::fs::create_dir_all(&project).unwrap();
        let p = project.shown();
        assert_eq!(view(&p)["files"], json!([]));
        assert_eq!(view(&p)["building"], false);
        assert!(!dir(&p).exists());
    }
}
