//! Jujutsu uses the same managed directory boundary as Git, with a separate
//! namespace. Never initialize a repository automatically or infer a Git branch.
use crate::{
    chat_tree::{self, ChatTree, canon},
    paths::{self, Start},
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn run(dir: &Path, args: &[&str]) -> Result<String, String> {
    let exe = paths::which("jj").ok_or("Install jj on this computer to use Jujutsu workspaces.")?;
    let mut cmd = Command::new(exe);
    paths::quiet(&mut cmd);
    cmd.current_dir(dir)
        .args(["--no-pager", "--color", "never"]);
    if !args.contains(&"--ignore-working-copy") && args.first() != Some(&"git") {
        // Narrow the user's policy, never replace e.g. none() with all().
        let current = run(
            dir,
            &[
                "--ignore-working-copy",
                "config",
                "get",
                "snapshot.auto-track",
            ],
        )?;
        let mut patterns = vec![
            ".env".to_string(),
            ".env.*".to_string(),
            ".agents/**".to_string(),
        ];
        patterns.extend(chat_tree::SECRET_NAMES.into_iter().map(str::to_owned));
        patterns.extend(
            chat_tree::SECRET_ENDS
                .iter()
                .map(|suffix| format!("*{suffix}")),
        );
        let exclude = patterns
            .iter()
            .map(|p| format!(r#"root-glob-i:"**/{p}""#))
            .collect::<Vec<_>>()
            .join(" | ");
        let filter = format!("({}) ~ ({exclude})", current.trim());
        cmd.arg("--config").arg(format!(
            "snapshot.auto-track={}",
            serde_json::Value::String(filter)
        ));
    }
    cmd.args(args);
    let result = cmd
        .run_output()
        .map_err(|e| format!("Cannot start jj. {e}"))?;
    if !result.status.success() {
        return Err(format!(
            "jj failed. {}",
            String::from_utf8_lossy(&result.stderr)
                .chars()
                .take(500)
                .collect::<String>()
                .trim()
        ));
    }
    String::from_utf8(result.stdout).map_err(|_| "Cannot safely read these jj paths.".into())
}
fn root(dir: &Path) -> Result<PathBuf, String> {
    let raw = run(dir, &["--ignore-working-copy", "workspace", "root"])?;
    let p = canon(Path::new(raw.trim_end_matches(['\n', '\r'])));
    if !p.join(".jj").is_dir() || !canon(dir).starts_with(&p) {
        return Err("Invalid jj workspace root.".into());
    }
    Ok(p)
}
pub fn choose(dir: &Path, method: &str) -> Result<&'static str, String> {
    let in_jj = dir.ancestors().any(|p| p.join(".jj").is_dir());
    if method == "jj" || method == "auto" && in_jj && paths::which("jj").is_some() {
        if !in_jj {
            return Err("Choose a project already initialized with jj.".into());
        }
        root(dir)?;
        return Ok("jj");
    }
    if method != "git" && method != "auto" {
        return Err("Unknown workspace method.".into());
    }
    match chat_tree::git_refusal(dir) {
        Some(e) => Err(e),
        None => Ok("git"),
    }
}
pub fn probe(dir: &Path) -> serde_json::Value {
    let selected = crate::extensions::method();
    let method = choose(dir, &selected);
    let git = chat_tree::git_refusal(dir);
    let jj = choose(dir, "jj").err();
    let local_only = selected == "auto"
        && method.is_err()
        && !dir.ancestors().any(|p| p.join(".jj").exists())
        && (!dir.ancestors().any(|p| p.join(".git").exists())
            || git.as_ref().is_some_and(|e| e.contains("no commits yet")));
    serde_json::json!({"ok":true,"default":selected,"localOnly":local_only,"can":method.is_ok(),"method":method.as_ref().ok(),"why":method.as_ref().err(),"gitError":git,"jjError":jj})
}
pub fn make(dir: &Path, title: &str) -> Result<ChatTree, String> {
    let top = root(dir)?;
    // Only a real launch snapshots. Never let a project probe track files. jj
    // normally auto-tracks every unignored file. Exclude common secret paths
    // from its first snapshot and reject a revision containing a private file.
    let snapshot = run(&top, &["log", "-r", "@", "--no-graph", "-T", "commit_id"])?;
    if snapshot.len() != 40 && snapshot.len() != 64
        || !snapshot.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("Cannot pin the jj revision.".into());
    }
    let files = run(
        &top,
        &[
            "--ignore-working-copy",
            "file",
            "list",
            "-r",
            &snapshot,
            "-T",
            r#"path ++ "\0""#,
        ],
    )?;
    if files
        .split_terminator('\0')
        .any(|p| chat_tree::looks_secret(&p.replace('\\', "/").to_ascii_lowercase()))
    {
        return Err(
            "This revision includes a private file. Exclude it before making a jj workspace."
                .into(),
        );
    }
    let sub = canon(dir)
        .strip_prefix(&top)
        .map_err(|_| "Project outside jj root.")?
        .to_string_lossy()
        .to_string();
    let home = chat_tree::root().join("jj").join(chat_tree::repo_key(&top));
    fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    if !chat_tree::under_root(&home) || canon(&home).starts_with(&top) {
        return Err("The workspace directory must be outside the project.".into());
    }
    let unique = getrandom::u64().map_err(|e| e.to_string())?;
    let name = format!("fridae-{}-{unique:016x}", chat_tree::slug(title));
    let path = home.join(&name);
    if fs::symlink_metadata(&path).is_ok() {
        return Err("That workspace name is in use.".into());
    }
    let path = path.display().to_string();
    run(
        &top,
        &[
            "workspace",
            "add",
            "--no-colocate",
            "--name",
            &name,
            "-r",
            &snapshot,
            &path,
        ],
    )?;
    let tree = ChatTree {
        path,
        branch: format!("jj/{name}"),
        base: snapshot,
        sub,
    };
    if !Path::new(&tree.path).join(&tree.sub).is_dir() || !valid(&tree) {
        discard(dir, &tree);
        return Err("The pinned revision has no usable project folder.".into());
    }
    Ok(tree)
}
pub fn valid(t: &ChatTree) -> bool {
    let path = Path::new(&t.path);
    let Some(name) = t.branch.strip_prefix("jj/") else {
        return false;
    };
    path.starts_with(chat_tree::root().join("jj"))
        && chat_tree::under_root(path)
        && path.file_name().and_then(|s| s.to_str()) == Some(name)
        && canon(&t.folder()).starts_with(canon(path))
        && root(path).is_ok_and(|p| p == canon(path))
        && run(
            path,
            &["--ignore-working-copy", "workspace", "root", "--name", name],
        )
        .is_ok_and(|p| canon(Path::new(p.trim_end())) == canon(path))
}
// Only for a newly allocated workspace that was never handed to a worker.
pub fn discard(source: &Path, t: &ChatTree) {
    if valid(t) {
        let name = &t.branch[3..];
        if run(
            source,
            &["--ignore-working-copy", "workspace", "root", "--name", name],
        )
        .is_ok_and(|p| canon(Path::new(p.trim_end())) == canon(Path::new(&t.path)))
        {
            let _ = run(source, &["workspace", "remove", name]);
        }
    }
}
pub fn status(t: &ChatTree) -> serde_json::Value {
    let mut v = t.json();
    v["present"] = valid(t).into();
    if v["present"] == true {
        match run(
            Path::new(&t.path),
            &["diff", "--summary", "--from", &t.base],
        ) {
            Ok(changes) => {
                v["changes"] = changes.lines().count().into();
                v["summary"] = changes.chars().take(1500).collect::<String>().into();
            }
            Err(e) => v["error"] = e.into(),
        }
    }
    v
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pinned_workspaces_restore_and_reject_secrets() {
        let dir = paths::test_dir("jj-source");
        if paths::which("jj").is_none() {
            return;
        }
        fs::create_dir_all(&dir).unwrap();
        assert!(choose(&dir, "jj").is_err());
        run(&dir, &["git", "init", "--no-colocate", "."]).unwrap();
        assert_eq!(choose(&dir, "auto").unwrap(), "jj");
        fs::write(dir.join("tracked"), "original").unwrap();
        let one = make(&dir, "first").unwrap();
        let two = make(&dir, "second").unwrap();
        assert_eq!(one.base, two.base);
        assert!(chat_tree::valid_worker(&one));
        assert_eq!(ChatTree::read(&one.json()), Some(one.clone()));
        fs::write(one.folder().join("tracked"), "first").unwrap();
        assert_eq!(
            fs::read_to_string(two.folder().join("tracked")).unwrap(),
            "original"
        );
        assert_eq!(fs::read_to_string(dir.join("tracked")).unwrap(), "original");
        assert_ne!(
            run(
                &one.folder(),
                &["log", "-r", "@", "--no-graph", "-T", "commit_id"]
            )
            .unwrap(),
            one.base
        );
        fs::write(dir.join(".env"), "dummy").unwrap();
        fs::write(dir.join(".NeTrC"), "dummy").unwrap();
        fs::write(dir.join("local-secret.PFX"), "dummy").unwrap();
        let three = make(&dir, "third").unwrap();
        assert!(!three.folder().join(".env").exists());
        assert!(!three.folder().join(".NeTrC").exists());
        assert!(!three.folder().join("local-secret.PFX").exists());
        discard(&dir, &three);
        assert!(!three.present());
        run(
            &dir,
            &["config", "set", "--repo", "snapshot.auto-track", "none()"],
        )
        .unwrap();
        fs::write(dir.join("local-only"), "do not automatically track").unwrap();
        let isolated = make(&dir, "narrow").unwrap();
        assert!(!isolated.folder().join("local-only").exists());
        run(&dir, &["file", "track", ".env"]).unwrap();
        assert!(make(&dir, "fourth").is_err());
    }
}
