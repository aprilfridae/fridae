//! The user's notes folders for Setup's "Your notes" row: how many notes and house rules there are, and opening the
//! folder. The notes themselves are written by the agents' tool (rbxnotes.py); these are the same folders: Knowledge
//! (`<home>/Knowledge`, every category, the user's own notes at any depth) for everything, and for one project its
//! own folder: a Roblox game's `Knowledge/Roblox/Games/<Game>`, any other project's `.fridae/notes`
//! (categories.rs). Before the move into Knowledge the old `<home>/notes` is read.

use std::{
    fs,
    path::{Path, PathBuf},
};

use serde_json::{json, Value};

use crate::{categories, paths::PATHS, projects};

const RULES_FILE: &str = "House rules.md";

pub fn all_dir(home: &Path) -> PathBuf {
    categories::all_notes(home)
}

/// (notes, house rules) in one folder: Markdown files other than House rules.md and hidden ones, and the bullets of
/// House rules.md.
pub fn counts(dir: &Path) -> (usize, usize) {
    let notes = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.ends_with(".md") && !name.starts_with('.') && name != RULES_FILE && e.path().is_file()
        })
        .count();
    let rules = fs::read_to_string(dir.join(RULES_FILE))
        .map(|t| t.lines().filter(|l| l.trim_start().starts_with("- ") || l.trim_start().starts_with("* ")).count())
        .unwrap_or(0);
    (notes, rules)
}

/// (notes, house rules) for everything: Knowledge's notes of the user's own at every depth (`categories::yours`), or
/// the old flat folder's before the move.
pub fn all_counts(dir: &Path) -> (usize, usize) {
    if dir.file_name().is_some_and(|n| n == "Knowledge") {
        (categories::yours(dir).len(), categories::rules_count(dir))
    } else {
        counts(dir)
    }
}

fn one(dir: PathBuf, all: bool) -> Value {
    let (notes, rules) = if all { all_counts(&dir) } else { counts(&dir) };
    json!({"notes": notes, "rules": rules, "folder": dir.display().to_string()})
}

/// GET /api/notes?path=<project>: the counts for everything and, for a known project, for that project.
pub fn info(project: &str) -> Value {
    let game = (!project.is_empty() && projects::known(project)).then(|| one(projects::notes_dir(&PATHS.home, project), false));
    json!({"all": one(all_dir(&PATHS.home), true), "game": game})
}

/// The folder a scope opens: only the notes folder for everything or a known project's own, never a path from the
/// request. `own`: a project's notes folder (`projects::notes_dir`).
pub fn folder_for(scope: &str, project: &str, home: &Path, known: impl Fn(&str) -> bool, own: impl Fn(&str) -> PathBuf) -> Option<PathBuf> {
    match scope {
        "all" => Some(all_dir(home)),
        "game" if !project.is_empty() && known(project) && Path::new(project).is_dir() => Some(own(project)),
        _ => None,
    }
}

/// POST /api/notes-open {scope, path}: show the folder in Finder or Explorer, creating it if it is missing.
pub fn open(scope: &str, project: &str) -> bool {
    let Some(dir) = folder_for(scope, project, &PATHS.home, projects::known, |p| projects::notes_dir(&PATHS.home, p)) else { return false };
    fs::create_dir_all(&dir).is_ok() && crate::paths::open_that(&dir).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_notes_and_rules() {
        let dir = std::env::temp_dir().join(format!("fridae notes é {}", std::process::id()));
        assert_eq!(counts(&dir), (0, 0), "a missing folder is empty");
        fs::create_dir_all(dir.join(".trash")).unwrap();
        fs::write(dir.join("Menu motion.md"), "x").unwrap();
        fs::write(dir.join("Café palette.md"), "x").unwrap();
        fs::write(dir.join(".tmp-1.md"), "x").unwrap();
        fs::write(dir.join(".trash").join("Old.md"), "x").unwrap();
        fs::write(dir.join(RULES_FILE), "# House rules\n\n- one\n- two\n* three\nnot a rule\n").unwrap();
        assert_eq!(counts(&dir), (2, 3));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_known_folders_open() {
        let home = Path::new("/h/Fridae Studios");
        let tmp = std::env::temp_dir();
        let project = tmp.to_str().unwrap();
        let own = |p: &str| categories::project_notes(home, p, false, "x");
        assert_eq!(folder_for("all", "", home, |_| false, own), Some(home.join("Knowledge")));
        assert_eq!(folder_for("game", project, home, |_| true, own), Some(tmp.join(".fridae").join("notes")));
        assert_eq!(folder_for("game", project, home, |_| false, own), None, "a project the app does not know");
        assert_eq!(folder_for("game", "", home, |_| true, own), None);
        assert_eq!(folder_for("../etc", project, home, |_| true, own), None);
    }

    #[test]
    fn a_roblox_games_notes_folder_is_in_knowledge() {
        let home = crate::paths::test_dir("notes-roblox-home");
        let _ = fs::remove_dir_all(&home);
        let game = crate::paths::test_dir("notes-roblox-game");
        fs::create_dir_all(&game).unwrap();
        let p = game.to_str().unwrap();
        let own = |q: &str| categories::project_notes(&home, q, true, "Obby Rush");
        // Until the one-time move is made the game's notes stay in its project.
        assert_eq!(folder_for("game", p, &home, |_| true, own), Some(game.join(".fridae").join("notes")));
        fs::create_dir_all(home.join("Knowledge").join(".fridae-vault")).unwrap();
        fs::write(home.join("Knowledge").join(".fridae-vault").join("sorted.json"), "{}").unwrap();
        assert_eq!(folder_for("game", p, &home, |_| true, own), Some(home.join("Knowledge").join("Roblox").join("Games").join("Obby Rush")));
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn everything_counts_the_users_own_notes_in_every_category() {
        let home = crate::paths::test_dir("notes-all-counts");
        let _ = fs::remove_dir_all(&home);
        let k = home.join("Knowledge");
        fs::create_dir_all(k.join("UI and UX").join("Motion")).unwrap();
        fs::create_dir_all(k.join("Roblox").join("Games").join("Obby")).unwrap();
        fs::create_dir_all(k.join(categories::STATE)).unwrap();
        fs::write(k.join(categories::STATE).join("sorted.json"), "{}").unwrap();
        fs::write(k.join("UI and UX").join("Motion").join("Springs.md"), "x").unwrap();
        fs::write(k.join("Writing.md"), "x").unwrap();
        fs::write(k.join("Roblox").join("Games").join("Obby").join("Lesson.md"), "x").unwrap();
        fs::write(k.join(RULES_FILE), "- one\n- two\n").unwrap();
        assert_eq!(all_dir(&home), k);
        assert_eq!(all_counts(&k), (2, 2), "a game's lessons are that game's, not everything's");
        let _ = fs::remove_dir_all(&home);
    }
}
