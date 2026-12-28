//! project_list, project_read, project_create, project_update and project_delete (ports of T3's project tools, with
//! Fridae's card where T3 refuses: below Full auto, and always for deleting a project or adding an existing folder).

use crate::prelude::*;
use crate::app_mcp::{
    Call, Failure, Hints, Outcome, ToolDef, access, card::CardSpec, chat_link, events, fail, invalid,
    obj_schema, project_id, project_link, prop_bool, prop_enum, prop_int, prop_str, prop_str_max, tool_def,
    trim_opt_str,
};
use crate::store_util::flat_ws;
use super::{
    cursor_of, max_len, opt_bool, opt_choice, opt_int, opt_text, page, project_chip, reads, text, words,
    writes_environment,
};

pub fn defs() -> Vec<ToolDef> {
    vec![
        tool_def("project_list", "List projects", "List projects. Pages can shift.", schema_list, Hints::READ, reads, |_| words("List", "Listing", "Listed", "projects", "Listed", "project list", "project lists"), list),
        tool_def("project_read", "Read a project", "Read one project: its folder, kind and chats.", schema_read, Hints::READ, reads, |_| words("Read", "Reading", "Read", "a project", "Read", "project", "projects"), read),
        tool_def("project_create", "Add a project", "Register a project folder. `createWorkspaceRootIfMissing` creates it; a registered folder is rejected. No `workspaceRoot`: makes a new folder from `title` in your projects folder. A new folder gets a git repository with an empty first commit unless `git` is false; an existing folder in no repository gets one too. Its result confirms it.", schema_create, Hints::WRITE, writes_environment, |_| words("Add", "Adding", "Added", "a project", "Added", "project", "projects"), create),
        tool_def("project_update", "Update a project", "Update one project's settings. Omitted fields are unchanged. Its result confirms it.", schema_update, Hints::WRITE, writes_environment, |_| words("Update", "Updating", "Updated", "a project", "Updated", "project", "projects"), update),
        tool_def("project_delete", "Delete a project", "Delete one project: its folder with every file in it, its chats and its Bot. Nonempty needs `force: true`. Its result confirms it.", schema_delete, Hints::WRITE, writes_environment, |_| words("Delete", "Deleting", "Deleted", "a project", "Deleted", "project", "projects"), delete),
    ]
}

fn project_id_prop() -> Value { prop_str("A project's id from project_list.") }
fn schema_list() -> Value { obj_schema(&[("cursor", prop_str("nextCursor from the page before.")), ("limit", prop_int(1, Some(100), "Max 100."))], &[]) }
fn schema_read() -> Value { obj_schema(&[("projectId", project_id_prop())], &["projectId"]) }
fn schema_create() -> Value {
    obj_schema(&[
        ("title", prop_str_max(80, "The project's name.")),
        ("workspaceRoot", prop_str("The project's folder (a full path).")),
        ("createWorkspaceRootIfMissing", prop_bool("")),
        ("git", prop_bool("Default true: start a git repository in a new folder.")),
        ("kind", prop_enum(&["roblox", "plain"], "")),
    ], &["title"])
}
fn schema_update() -> Value {
    obj_schema(&[
        ("projectId", project_id_prop()),
        ("title", prop_str_max(80, "The name Fridae shows. Its folder keeps its own name.")),
        ("kind", prop_enum(&["roblox", "plain", "auto"], "auto: the folder decides.")),
    ], &["projectId"])
}
fn schema_delete() -> Value { obj_schema(&[("projectId", project_id_prop()), ("force", prop_bool(""))], &["projectId"]) }

/// A project as agents see it, from `projects::describe`.
fn item(d: &Value) -> Value {
    let (path, name) = (d.text("path"), d.text("name"));
    let id = project_id(path);
    json!({"projectId": id, "name": name, "path": path, "kind": if d["kind"] == "game" { "roblox" } else { "plain" }, "git": d["git"] == true, "link": project_link(&id, name)})
}

/// The folder of the project an id names (a project whose folder is gone is not listed, as on the page).
pub(crate) fn path_of(id: &str) -> Option<String> {
    // (a project's further Bot is told its own id after a colon: `manager::seat_id`)
    let id = id.split(':').next().unwrap_or("");
    projects::list().iter().filter_map(|p| p.str("path")).find(|p| project_id(p) == id.trim()).owned()
}

pub(crate) fn not_found() -> Failure {
    invalid("That project was not found. project_list names them.")
}

fn found(args: &Object) -> Result<String, Failure> {
    let id = text(args, "projectId").ok_or_else(|| invalid("Pass projectId."))?;
    path_of(id).ok_or_else(not_found)
}

/// The most saved chats `project_read` names, the newest. (An AI reads them all at once; `chat_list` has pages.)
const SAVED_MOST: usize = 200;

/// The chats in a project: open ones, then saved ones.
fn chats_in(path: &str) -> Vec<Value> {
    let mut out: Vec<Value> = agents::agents()
        .iter()
        .filter(|a| a.project().is_some_and(|p| projects::same(&p, path)) && !crate::manager::unused(&a.id))
        .map(|a| json!({"chatId": a.id, "title": a.name(), "link": chat_link(&a.id, &a.name()), "open": true}))
        .collect();
    let saved = agents::history();
    for c in saved.iter().filter(|c| c.str("project").is_some_and(|p| projects::same(p, path)) && !crate::manager::unused(c.text("id"))).take(SAVED_MOST) {
        let (id, title) = (c.text("id"), c.str("name").unwrap_or("Chat"));
        out.push(json!({"chatId": id, "title": title, "link": chat_link(id, title), "open": false}));
    }
    out
}

pub(super) fn list(_call: &Call, args: &Object) -> Outcome {
    let limit = opt_int(args, "limit", 1, 100)?.unwrap_or(25) as usize;
    let all: Vec<Value> = projects::list().iter().map(item).collect();
    let (projects, next) = page(&all, cursor_of(args)?, limit);
    Ok(json!({"projects": projects, "nextCursor": next}))
}

fn chip_of(out: &Value) -> Value {
    project_chip(out.text("projectId"), out.text("name"))
}

fn read(call: &Call, args: &Object) -> Outcome {
    let path = found(args)?;
    let d = projects::describe(&path);
    let mut out = item(&d);
    out["bible"] = json!(d["bible"] == true);
    out["chats"] = json!(chats_in(&path));
    call.links(vec![chip_of(&out)]);
    Ok(out)
}

/// A changed project's result, its chip on the row, and the window told.
fn changed(call: &Call, d: &Value) -> Value {
    let out = item(d);
    call.links(vec![chip_of(&out)]);
    events::projects_changed();
    out
}

fn kind_name(kind: &str) -> &'static str {
    if projects::kind_word(Some(kind)) == Some("game") { "Roblox" } else { "plain" }
}

fn quote(s: &str) -> String {
    format!("\"{s}\"")
}

fn create(call: &Call, args: &Object) -> Outcome {
    let title = text(args, "title").ok_or_else(|| invalid("Pass a title."))?.to_string();
    max_len("title", &title, 80)?;
    let kind = opt_choice(args, "kind", &["roblox", "plain"])?;
    let git = opt_bool(args, "git")?.unwrap_or(true);
    let make_missing = opt_bool(args, "createWorkspaceRootIfMissing")?.unwrap_or(false);
    let root = trim_opt_str(args, "workspaceRoot")?;
    let caller = access::writing_caller(call.scope)?;
    let made = match root {
        None => {
            let parent = if projects::kind_word(kind.as_deref()) == Some("game") { projects::default_parent() } else { projects::default_parent_plain() };
            let card = CardSpec { title: "Make a project".into(), text: format!("Make a new project folder {} in {}.", quote(&title), parent.display()), allow: "Make it".into() };
            access::environment_gate(call, &caller, card, false)?;
            projects::create(&title, None, git, kind.as_deref())
        }
        Some(root) => {
            let dir = Path::new(&root);
            if !dir.is_absolute() || !paths::on_local_disk(&root) {
                return Err(invalid("workspaceRoot must be a full path on a local disk."));
            }
            if projects::known(&root) {
                return Err(invalid("That folder is already a project."));
            }
            if dir.is_dir() {
                // an existing folder is always asked about: its files become the AIs' to work in
                let card = CardSpec { title: "Add a project".into(), text: format!("Add the folder {} to your projects.", dir.display()), allow: "Add it".into() };
                access::environment_gate(call, &caller, card, true)?;
                projects::add(&root, kind.as_deref())
            } else if make_missing {
                let (Some(parent), Some(name)) = (dir.parent(), dir.file_name()) else {
                    return Err(invalid("workspaceRoot must name a folder inside another."));
                };
                let parent_str = parent.shown();
                if !paths::on_local_disk(&parent_str) {
                    return Err(invalid("workspaceRoot must name a folder on a local disk."));
                }
                let name = name.shown();
                let card = CardSpec { title: "Make a project".into(), text: format!("Make a new project folder {} in {}.", quote(&name), parent.display()), allow: "Make it".into() };
                // a new folder in the user's projects folders goes ahead in Full auto; one anywhere else an AI names is
                // always asked about (it could be made anywhere the app may write)
                let usual = [projects::default_parent(), projects::default_parent_plain()].iter().any(|p| projects::same(&p.shown(), &parent.shown()));
                access::environment_gate(call, &caller, card, !usual)?;
                projects::create(&name, Some(&parent.shown()), git, kind.as_deref())
            } else {
                return Err(invalid("That folder does not exist. Pass createWorkspaceRootIfMissing: true to make it."));
            }
        }
    };
    let d = made.map_err(|e| invalid(e))?;
    let path = d.text("path").to_string();
    if projects::describe(&path).str("name") != Some(title.as_str()) {
        let _ = projects::rename(&path, &title);
    }
    let mut out = changed(call, &projects::describe(&path));
    if let Some(note) = d.str("note").nonempty() {
        out["note"] = json!(note);
    }
    Ok(out)
}

fn update(call: &Call, args: &Object) -> Outcome {
    let path = found(args)?;
    let title = opt_text(args, "title")?.map(|t| flat_ws(&t));
    if title.as_deref() == Some("") {
        return Err(invalid("Give the project a name."));
    }
    if let Some(t) = &title {
        max_len("title", t, 80)?;
    }
    let kind = opt_choice(args, "kind", &["roblox", "plain", "auto"])?;
    if title.is_none() && kind.is_none() {
        return Err(invalid("Pass title or kind."));
    }
    let caller = access::writing_caller(call.scope)?;
    let old = projects::describe(&path).text("name").to_string();
    let shown = title.clone().unwrap_or_else(|| old.clone());
    let rename_line = title.as_ref().map(|t| format!("Rename {} to {}. Its folder keeps its own name.", quote(&old), quote(t)));
    let kind_line = kind.as_ref().map(|k| match k.as_str() {
        "auto" => format!("Let its folder decide whether {} is a Roblox project.", quote(&shown)),
        k => format!("Make {} a {} project.", quote(&shown), kind_name(k)),
    });
    let card = match (rename_line, kind_line) {
        (Some(r), None) => CardSpec { title: "Rename project".into(), text: r, allow: "Rename it".into() },
        (None, Some(k)) => CardSpec { title: "Change project type".into(), text: k, allow: "Change it".into() },
        (Some(r), Some(k)) => CardSpec { title: "Update project".into(), text: format!("{r} {k}"), allow: "Change it".into() },
        (None, None) => return Err(invalid("Pass title or kind.")),
    };
    access::environment_gate(call, &caller, card, false)?;
    if let Some(t) = &title {
        projects::rename(&path, t).map_err(|e| invalid(e))?;
    }
    if let Some(k) = &kind {
        projects::set_kind(&path, k).map_err(|e| invalid(e))?;
    }
    Ok(changed(call, &projects::describe(&path)))
}

fn delete(call: &Call, args: &Object) -> Outcome {
    let id = text(args, "projectId").ok_or_else(|| invalid("Pass projectId."))?;
    // (also one whose folder is gone, which no list shows)
    let path = path_of(id).or_else(|| projects::saved_paths().into_iter().find(|p| project_id(p) == id.trim())).ok_or_else(not_found)?;
    let force = opt_bool(args, "force")?.unwrap_or(false);
    let caller = access::writing_caller(call.scope)?;
    if !force && !chats_in(&path).is_empty() {
        return Err(invalid("This project has chats. Pass force: true to delete it with them."));
    }
    let name = projects::describe(&path).text("name").to_string();
    let card = CardSpec { title: "Delete project".into(), text: format!("Delete {}: its folder with every file in it, its chats and its Bot.", quote(&name)), allow: "Delete it".into() };
    access::environment_gate(call, &caller, card, true)?;
    let id = project_id(&path);
    call.links(vec![project_chip(&id, &name)]);
    // a chat of the project goes with it, so its turn is let end first: it still tells the user what it did
    if caller.agent.project().is_some_and(|p| projects::same(&p, &path)) {
        let me = caller.agent.clone();
        thread::spawn(move || {
            let end = Instant::now() + LAST_WORDS;
            while me.is_working() && Instant::now() < end { sleep(millis(200)); }
            agents::delete_project(&path);
        });
        return Ok(json!({"projectId": id, "deleted": true, "note": "This chat is one of the project's: it is deleted with it as soon as your turn ends. Say so in a sentence and stop."}));
    }
    let files = agents::delete_project(&path);
    Ok(json!({"projectId": id, "deleted": true, "files": files.said()}))
}
/// How long a chat that deletes its own project may still talk.
const LAST_WORDS: Duration = secs(60);

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use crate::app_mcp::project_id;
    use crate::projects;
    use serde_json::{Value, json};

    fn registered(name: &str) -> (String, String) {
        let dir = project_dir(name);
        let p = projects::add(&dir, Some("plain")).unwrap();
        let path = p["path"].as_str().unwrap().to_string();
        (project_id(&path), path)
    }

    fn name_of(path: &str) -> String {
        projects::describe(path)["name"].as_str().unwrap().to_string()
    }

    /// Every project gets a Bot, whose chat these tests do not count.
    fn without_its_bot(path: &str) {
        if let Some(m) = crate::manager::of_project(path) { crate::manager::forget(path); crate::agents::remove_agent(&m.chat); }
    }

    #[test]
    fn project_list_and_read() {
        let _serial = serial();
        let (id, path) = registered("list");
        without_its_bot(&path);
        let a = caller(false);
        let mut all: Vec<Value> = Vec::new();
        let mut cursor = Value::Null;
        loop {
            let got = ok(&call(&a, "project_list", json!({"cursor": cursor, "limit": 1})));
            all.extend(got["projects"].as_array().unwrap().iter().cloned());
            cursor = got["nextCursor"].clone();
            if cursor.is_null() {
                break;
            }
        }
        let mine = all.iter().find(|p| p["projectId"] == id.as_str()).expect("listed");
        assert_eq!(mine["path"], path.as_str());
        assert_eq!(mine["kind"], "plain");
        assert_eq!(mine["link"], crate::app_mcp::project_link(&id, &name_of(&path)));
        let read = ok(&call(&a, "project_read", json!({"projectId": id})));
        assert_eq!(read["projectId"], id.as_str());
        assert_eq!(read["chats"], json!([]));
        assert_eq!(err(&call(&a, "project_read", json!({"projectId": "pnope"}))).0, "invalid_request");
        crate::app_mcp::drop_chat(&a);
        projects::forget(&path);
    }

    #[test]
    fn project_read_names_the_newest_chats_of_a_long_list() {
        let _serial = serial();
        let (id, path) = registered("many-chats");
        without_its_bot(&path);
        let a = caller(false);
        let store = crate::chat_db::ChatDb::shared();
        let ids: Vec<String> = (0..205).map(|i| format!("c{i}-many")).collect();
        for (i, c) in ids.iter().enumerate() {
            store.save_chat_json(c, "active", &json!({"id": c, "name": "Old", "project": path, "updated": i as f64 + 1.0, "events": []})).unwrap();
        }
        let read = ok(&call(&a, "project_read", json!({"projectId": id})));
        let chats = read["chats"].as_array().unwrap();
        assert_eq!((chats.len(), chats[0]["chatId"].as_str()), (200, Some("c204-many")));
        ids.iter().for_each(|c| assert!(store.purge_chat(c)));
        crate::app_mcp::drop_chat(&a);
        projects::forget(&path);
    }

    #[test]
    fn project_tools_full_auto_no_card() {
        let _serial = serial();
        let (id, path) = registered("fullauto");
        let a = caller(true);
        let n = bus_len();
        let got = ok(&call(&a, "project_update", json!({"projectId": id, "title": "Renamed Full"})));
        assert_eq!(got["name"], "Renamed Full");
        assert_eq!(name_of(&path), "Renamed Full");
        assert!(bus_since(n).iter().any(|e| e["kind"] == "projects_changed"));
        assert!(cards(&a).is_empty());
        let row = a.log_snapshot().into_iter().rev().find(|e| e["kind"] == "apptool").unwrap();
        assert_eq!(row["links"][0]["kind"], "project");
        crate::app_mcp::drop_chat(&a);
        projects::forget(&path);
    }

    #[test]
    fn project_delete_always_asks_and_takes_the_folder_and_the_chats() {
        let _serial = serial();
        let (id, path) = registered("delete");
        let a = caller(true);
        // a chat in it makes it nonempty; that it works is no reason to keep the project
        let other = crate::app_mcp::test_chat("claude");
        assert!(other.set_project(&path));
        other.set_running_for_test(true);
        let (code, msg) = err(&call(&a, "project_delete", json!({"projectId": id})));
        assert_eq!((code.as_str(), msg.as_str()), ("invalid_request", "This project has chats. Pass force: true to delete it with them."));
        let card = answer_card(&a, false);
        assert_eq!(err(&call(&a, "project_delete", json!({"projectId": id, "force": true}))).0, "declined");
        card.join().unwrap();
        assert!(projects::known(&path) && std::path::Path::new(&path).is_dir() && other.is_working(), "nothing happens before the yes");
        let card = answer_card(&a, true);
        let got = ok(&call(&a, "project_delete", json!({"projectId": id, "force": true})));
        assert_eq!((got["projectId"].as_str(), got["deleted"].as_bool(), got["files"].as_str()), (Some(id.as_str()), Some(true), Some("Its files are in the Trash for 7 days.")));
        let card = card.join().unwrap();
        assert_eq!((card["title"].as_str(), card["allow"].as_str()), (Some("Delete project"), Some("Delete it")));
        assert!(!projects::known(&path) && !std::path::Path::new(&path).exists() && crate::agents::get(&other.id).is_none());
        // one whose folder is gone, asked for by a chat of its own: it goes once that chat's turn is over
        let (id, path) = registered("delete-own");
        std::fs::remove_dir_all(&path).unwrap();
        a.set_running_for_test(false);
        assert!(a.set_project(&path));
        a.set_running_for_test(true);
        let card = answer_card(&a, true);
        assert_eq!(ok(&call(&a, "project_delete", json!({"projectId": id, "force": true})))["deleted"], true);
        card.join().unwrap();
        assert!(projects::known(&path) && crate::agents::get(&a.id).is_some());
        a.set_running_for_test(false);
        until("the project and its chat to go", || !projects::known(&path) && crate::agents::get(&a.id).is_none());
    }

    #[test]
    fn project_create_existing_folder_always_asks() {
        let _serial = serial();
        let dir = project_dir("existing");
        let a = caller(true);
        let card = answer_card(&a, true);
        let got = ok(&call(&a, "project_create", json!({"title": "Existing", "workspaceRoot": dir, "kind": "plain"})));
        let card = card.join().unwrap();
        assert_eq!((card["title"].as_str(), card["allow"].as_str()), (Some("Add a project"), Some("Add it")));
        assert!(projects::known(&dir));
        assert_eq!(got["projectId"], project_id(&dir));
        let (code, msg) = err(&call(&a, "project_create", json!({"title": "Existing", "workspaceRoot": dir})));
        assert_eq!((code.as_str(), msg.as_str()), ("invalid_request", "That folder is already a project."));
        projects::forget(&dir);
        // a folder that is not there yet, made on request outside the projects folders: asked about even in Full auto
        let parent = project_dir("made");
        let made = std::path::Path::new(&parent).join("Fresh One").display().to_string();
        assert_eq!(err(&call(&a, "project_create", json!({"title": "Fresh One", "workspaceRoot": made}))).0, "invalid_request");
        let card = answer_card(&a, true);
        let got = ok(&call(&a, "project_create", json!({"title": "Fresh One", "workspaceRoot": made, "createWorkspaceRootIfMissing": true})));
        let card = card.join().unwrap();
        assert_eq!((card["title"].as_str(), card["allow"].as_str()), (Some("Make a project"), Some("Make it")), "Full auto: still a card for a folder anywhere");
        assert!(std::path::Path::new(&made).is_dir());
        projects::forget(got["path"].as_str().unwrap());
        crate::app_mcp::drop_chat(&a);
    }
}
