//! Manual access to original note folders. Never create a database or scan them on startup.

use crate::prelude::*;
use crate::categories;

pub fn all_dir(home: &Path) -> PathBuf {
    categories::all_notes(home)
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
    fs::create_dir_all(&dir).is_ok() && paths::open_that(&dir).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
