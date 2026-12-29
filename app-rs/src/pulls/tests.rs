//! Requests against real repositories: kept in Fridae, and on the GitHub stand-in (`github::tests`), never the real one.
use super::*;
use crate::{
    agents::Agent,
    app_mcp::tools::testing,
    chat_tree::ChatTree,
    github::tests::{git_ok, setup, sh_git, signed_in, Stub, StubPull, TOKEN},
};
use std::fs;

/// A chat at work in a worktree of its own, open in the app; gone again when the test is over.
struct Chat(Arc<Agent>);
impl Drop for Chat {
    fn drop(&mut self) { agents::unregister_open_for_test(&self.0.id); }
}
impl std::ops::Deref for Chat {
    type Target = Arc<Agent>;
    fn deref(&self) -> &Arc<Agent> { &self.0 }
}

fn chat(project: &str, words: &str) -> Chat {
    let a = Agent::detached_for_test(&format!("c-pull-{}", paths::random_hex(3)), Some(project));
    agents::register_open_for_test(&a);
    assert_eq!(a.tree_api("want")["state"]["wanted"], true);
    assert!(a.ready_tree(words));
    a.set_idle_state_for_test(true);
    Chat(a)
}

fn tree(a: &Agent) -> ChatTree { a.tree().expect("a worktree of its own") }
fn write(dir: &Path, file: &str, text: &str) { fs::write(dir.join(file), text).unwrap(); }
fn save(dir: &Path, file: &str, text: &str, message: &str) {
    write(dir, file, text);
    sh_git(dir, &["add", "-A"]);
    sh_git(dir, &["commit", "-q", "-m", message]);
}
fn head(dir: &Path, rev: &str) -> String { sh_git(dir, &["rev-parse", rev]) }
fn say(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or("").to_string() }

/// A project with a commit on main and nowhere online, as a known project.
fn alone() -> (std::sync::MutexGuard<'static, ()>, Stub, String) {
    let (held, s) = setup(&[], vec![]);
    let path = crate::github::tests::project(&s);
    (held, s, path)
}

/// The same, on the stand-in GitHub as tester/my-game.
fn on_github() -> (std::sync::MutexGuard<'static, ()>, Stub, String) {
    let (held, s, path) = alone();
    signed_in();
    crate::github::put(&path, "my-game", true);
    assert_eq!(crate::github::tests::finished(&path)["ok"], true);
    (held, s, path)
}

#[test]
fn a_project_with_no_github_gets_the_same_flow_inside_fridae() {
    let (_held, s, path) = alone();
    let dir = Path::new(&path);
    let a = chat(&path, "Make the sword shine");
    let t = tree(&a);
    save(&t.folder(), "sword.luau", "shine = true\n", "Shine");
    write(&t.folder(), "notes.md", "how it shines\n"); // left uncommitted: it goes in too
    let w = a.pull_work().unwrap();
    let v = open(&w, "Make swords shine", "They shine now. Looked at one.", false).unwrap();
    assert_eq!((v["number"].as_u64(), say(&v, "state"), say(&v, "step"), say(&v, "repo")), (Some(1), "open".into(), "ready".into(), String::new()), "{v}");
    assert_eq!(say(&v, "said"), "Opened pull request #1, kept in Fridae.");
    assert_eq!((v["files"].as_u64(), v["commits"].as_u64()), (Some(2), Some(2)));
    assert!(s.log.lock().unwrap().is_empty(), "nothing is asked of GitHub");
    assert!(!dir.join("sword.luau").exists(), "main has nothing of it yet");
    // the page learns of it with the chat, and in the project's list
    assert_eq!(a.pull_api("pull_state", &json!({}))["state"]["pull"]["number"], 1);
    assert_eq!((list(&path, false)["open"].as_u64(), say(&list(&path, false)["pulls"][0], "title")), (Some(1), "Make swords shine".into()));
    // more work goes to the same one, and its words stay unless new ones are given
    save(&t.folder(), "shield.luau", "shine = true\n", "Shields too");
    let v = open(&a.pull_work().unwrap(), "", "", false).unwrap();
    assert_eq!((v["number"].as_u64(), say(&v, "title"), v["commits"].as_u64()), (Some(1), "Make swords shine".into(), Some(3)));
    // what the chat commits after that waits: Merge takes what was proposed
    save(&t.folder(), "later.luau", "half done\n", "Half an idea");
    assert_eq!(list(&path, false)["pulls"][0]["commits"], 3);
    assert_ne!(chat_tree::status(&t)["head"], brief(&path, &t.branch)["head"], "the menu offers to update it");
    let v = merge(&path, &Which::Branch(&w.branch), How::default(), None).unwrap();
    assert!(!dir.join("later.luau").exists());
    assert_eq!(chat_tree::status(&t)["ahead"], 1, "it is still the chat's, for the next request");
    sh_git(&t.folder(), &["reset", "-q", "--hard", "HEAD~1"]);
    settle(&path, &t); // what its next message does
    // merged: a merge commit on main, its files in the project's folder, the chat's branch on from there
    assert_eq!((say(&v, "state"), say(&v, "said"), say(&v, "note")), ("merged".into(), "Merged #1 into main.".into(), String::new()), "{v}");
    assert_eq!(sh_git(dir, &["log", "-1", "--format=%s%n%b", "main"]), "Merge #1: Make swords shine\nThey shine now. Looked at one.");
    assert_eq!(sh_git(dir, &["rev-list", "--count", "--merges", "main"]), "1");
    assert!(dir.join("sword.luau").exists() && dir.join("notes.md").exists() && dir.join("shield.luau").exists());
    assert_eq!(head(&t.folder(), "HEAD"), head(dir, "main"), "what the chat does next starts from the merge");
    assert_eq!(chat_tree::status(&t)["ahead"], 0);
    // merging again changes nothing; new work is a new request
    assert_eq!(say(&merge(&path, &Which::Number(1, None), How::default(), None).unwrap(), "said"), "#1 is merged already.");
    assert!(open(&a.pull_work().unwrap(), "", "", false).unwrap_err().contains("nothing on fridae/make-the-sword-shine that main doesn't have"));
    save(&t.folder(), "axe.luau", "shine = false\n", "Dull axes");
    assert_eq!(open(&a.pull_work().unwrap(), "Dull axes", "", false).unwrap()["number"], 2);
    // closed: the branch and its commits stay
    let v = close(&path, &Which::Number(2, None)).unwrap();
    assert_eq!((say(&v, "state"), say(&v, "said")), ("closed".into(), "Closed #2. Its branch stays.".into()));
    assert!(git_ok(dir, &["rev-parse", "--verify", &t.branch]) && !dir.join("axe.luau").exists());
    assert!(merge(&path, &Which::Number(2, None), How::default(), None).unwrap_err().contains("closed without merging"));
}

#[test]
fn a_merge_never_touches_changes_nobody_committed_and_conflicts_stay_out_of_main() {
    let (_held, _s, path) = alone();
    let dir = Path::new(&path);
    let (a, b) = (chat(&path, "one"), chat(&path, "two"));
    save(&tree(&a).folder(), "GAME.md", "# One\n", "One");
    save(&tree(&b).folder(), "GAME.md", "# Two\n", "Two");
    for c in [&a, &b] { open(&c.pull_work().unwrap(), "", "", false).unwrap(); }
    // the user's own unsaved edit in the way: refused, named, and nothing of the user's is even written again
    write(dir, "GAME.md", "# Mine\n");
    write(dir, "todo.txt", "buy milk\n");
    sh_git(dir, &["add", "todo.txt"]);
    let written = || ["GAME.md", "todo.txt"].map(|f| fs::metadata(dir.join(f)).unwrap().modified().unwrap());
    let before = written();
    let why = merge(&path, &Which::Number(1, None), How::default(), None).unwrap_err();
    assert_eq!(why, "The project's folder has changes in the way that aren't committed: GAME.md. Commit or undo them, then merge.");
    assert_eq!((fs::read_to_string(dir.join("GAME.md")).unwrap(), written()), ("# Mine\n".into(), before));
    assert!(!git_ok(dir, &["rev-parse", "--verify", "--quiet", "MERGE_HEAD"]));
    // nor a file git ignores where the request adds one: git alone would write over it
    sh_git(dir, &["checkout", "-q", "--", "GAME.md"]);
    write(&dir.join(".git/info"), "exclude", "local.json\n");
    write(dir, "local.json", "mine\n");
    write(&tree(&a).folder(), "local.json", "theirs\n");
    sh_git(&tree(&a).folder(), &["add", "-f", "local.json"]);
    open(&a.pull_work().unwrap(), "", "", false).unwrap();
    let why = merge(&path, &Which::Number(1, None), How::default(), None).unwrap_err();
    assert_eq!(why, "The project's folder has files of its own, not kept in git, where the merge adds some: local.json. Move or rename them, then merge.");
    assert_eq!(fs::read_to_string(dir.join("local.json")).unwrap(), "mine\n");
    fs::remove_file(dir.join("local.json")).unwrap();
    // an unsaved file that is not in the way stays as it is, ready for the user's own commit
    merge(&path, &Which::Number(1, None), How::default(), None).unwrap();
    assert_eq!((fs::read_to_string(dir.join("GAME.md")).unwrap(), sh_git(dir, &["status", "--porcelain", "todo.txt"]), written()[1]), ("# One\n".into(), "A  todo.txt".into(), before[1]));
    // the other one conflicts now: said, with the file, and main is left alone, also when asked to go ahead anyway
    let v = look(&path, &Which::Number(2, None), true).unwrap();
    assert_eq!((say(&v, "step"), say(&v, "say"), v["conflicts"].clone()), ("conflicts".into(), "Conflicts with main".into(), json!(["GAME.md"])), "{v}");
    let before = head(dir, "main");
    let why = merge(&path, &Which::Number(2, None), How { anyway: true, ..How::default() }, None).unwrap_err();
    assert!(why.starts_with("#2 conflicts with main in GAME.md."), "{why}");
    assert_eq!(head(dir, "main"), before);
    // settled on its branch, it merges
    let t = tree(&b).folder();
    assert!(!git_ok(&t, &["merge", "main"]));
    save(&t, "GAME.md", "# One and two\n", "Both");
    assert_eq!(say(&open(&b.pull_work().unwrap(), "", "", false).unwrap(), "step"), "ready");
    merge(&path, &Which::Number(2, None), How::default(), None).unwrap();
    assert_eq!(fs::read_to_string(dir.join("GAME.md")).unwrap(), "# One and two\n");
}

#[test]
fn a_base_nobody_has_checked_out_and_a_merge_made_by_hand_are_followed() {
    let (_held, _s, path) = alone();
    let dir = Path::new(&path);
    let (a, b) = (chat(&path, "alpha"), chat(&path, "beta"));
    save(&tree(&a).folder(), "a.txt", "a\n", "A");
    save(&tree(&b).folder(), "b.txt", "b\n", "B");
    for c in [&a, &b] { open(&c.pull_work().unwrap(), "", "", false).unwrap(); }
    // the project's folder is on another branch: main moves, that folder doesn't
    sh_git(dir, &["checkout", "-q", "-b", "elsewhere"]);
    merge(&path, &Which::Number(1, None), How::default(), None).unwrap();
    assert!(!dir.join("a.txt").exists() && git_ok(dir, &["cat-file", "-e", "main:a.txt"]));
    assert_eq!(sh_git(dir, &["rev-parse", "--abbrev-ref", "HEAD"]), "elsewhere");
    // merged with git by hand: noticed
    sh_git(dir, &["checkout", "-q", "main"]);
    sh_git(dir, &["merge", "-q", "--no-edit", &tree(&b).branch]);
    let all = list(&path, false);
    assert_eq!((all["open"].as_u64(), say(&all["pulls"][0], "state")), (Some(0), "merged".into()), "{all}");
}

#[test]
fn on_github_a_request_is_sent_checked_merged_and_brought_home() {
    let (_held, s, path) = on_github();
    let dir = Path::new(&path);
    let bare = s.bare("tester/my-game");
    let a = chat(&path, "Make the sword shine");
    let t = tree(&a);
    save(&t.folder(), "sword.luau", "shine = true\n", "Shine");
    let home = paths::home_dir().display().to_string();
    let v = open(&a.pull_work().unwrap(), "Make swords shine", &format!("See {home}/notes. Key {TOKEN}"), false).unwrap();
    assert_eq!((v["number"].as_u64(), say(&v, "url"), say(&v, "said")), (Some(1), format!("{}/tester/my-game/pull/1", s.url), "Opened pull request #1 on tester/my-game.".into()), "{v}");
    let sent = s.asked("/repos/tester/my-game/pulls").remove(0);
    assert_eq!((sent["head"].as_str(), sent["base"].as_str(), sent["title"].as_str()), (Some(t.branch.as_str()), Some("main"), Some("Make swords shine")));
    let body = sent["body"].as_str().unwrap();
    assert!(body.starts_with("See ~/notes.") && !body.contains(TOKEN), "nothing private goes out: {body}");
    // checks run: Merge waits when asked to, and only the checks passing lets it go
    let run = |status: &str, conclusion: &str| json!({"__typename": "CheckRun", "name": "tests", "status": status, "conclusion": conclusion, "detailsUrl": "https://example.com/1"});
    *s.checks.lock().unwrap() = vec![run("IN_PROGRESS", ""), json!({"__typename": "StatusContext", "context": "lint", "state": "SUCCESS", "targetUrl": ""})];
    let v = look(&path, &Which::Number(1, None), true).unwrap();
    assert_eq!((say(&v, "step"), say(&v, "say"), say(&v, "chat")), ("running".into(), "1 of 2 checks done".into(), a.id.clone()), "{v}");
    assert!(merge(&path, &Which::Number(1, None), How::default(), None).unwrap_err().contains("still running"));
    let v = merge(&path, &Which::Number(1, None), How { when_ready: true, ..How::default() }, None).unwrap();
    assert_eq!((say(&v, "state"), v["auto"].as_bool()), ("open".into(), Some(true)));
    assert_eq!(a.pull_api("pull_state", &json!({}))["state"]["pull"]["auto"], true, "the chat's chip says so");
    watch(&path);
    assert_eq!(s.pulls.lock().unwrap()[0].state, "OPEN", "not while they run");
    // a failed check takes the waiting merge back and is named
    *s.checks.lock().unwrap() = vec![run("COMPLETED", "FAILURE")];
    watch(&path);
    let v = look(&path, &Which::Number(1, None), true).unwrap();
    assert_eq!((say(&v, "step"), say(&v, "say"), v["auto"].as_bool()), ("failing".into(), "1 check failed".into(), Some(false)), "{v}");
    assert_eq!(merge(&path, &Which::Number(1, None), How::default(), None).unwrap_err(), "1 check failed on #1: tests.");
    // a sign-in that may not read checks: said, never taken for ready
    *s.checks.lock().unwrap() = vec![json!({"hidden": true})];
    let v = look(&path, &Which::Number(1, None), true).unwrap();
    assert_eq!((say(&v, "step"), say(&v, "say")), ("review".into(), "Its checks can't be read with this GitHub sign-in".into()), "{v}");
    assert_eq!(merge(&path, &Which::Number(1, None), How { when_ready: true, ..How::default() }, None).unwrap_err(), "#1 isn't merged. Its checks can't be read with this GitHub sign-in. Look at it on GitHub.");
    // fixed and sent again: the same request, its words kept
    save(&t.folder(), "sword.luau", "shine = 1\n", "Fix");
    let v = open(&a.pull_work().unwrap(), "", "", false).unwrap();
    assert_eq!((v["number"].as_u64(), say(&v, "title")), (Some(1), "Make swords shine".into()));
    assert_eq!(s.pulls.lock().unwrap()[0].title, "Make swords shine");
    merge(&path, &Which::Number(1, None), How { when_ready: true, anyway: false }, None).unwrap_err();
    *s.checks.lock().unwrap() = vec![run("IN_PROGRESS", "")];
    merge(&path, &Which::Number(1, None), How { when_ready: true, anyway: false }, None).unwrap();
    *s.checks.lock().unwrap() = vec![run("COMPLETED", "SUCCESS")];
    watch(&path); // they passed: it merges by itself
    assert_eq!(s.pulls.lock().unwrap()[0].state, "MERGED");
    // home again: main here is GitHub's, files and all; the branch is gone there and kept here; the chat goes on
    assert_eq!(head(dir, "main"), head(&bare, "main"));
    assert_eq!((head(dir, "refs/remotes/origin/main"), fs::read_to_string(dir.join("sword.luau")).unwrap()), (head(&bare, "main"), "shine = 1\n".into()));
    assert!(!git_ok(&bare, &["rev-parse", "--verify", "--quiet", &t.branch]) && git_ok(dir, &["rev-parse", "--verify", "--quiet", &t.branch]));
    assert_eq!(head(&t.folder(), "HEAD"), head(dir, "main"));
    assert_eq!(brief(&path, &t.branch)["state"], "merged");
    let config = fs::read_to_string(dir.join(".git/config")).unwrap();
    assert!(!config.contains(TOKEN) && !fs::read_to_string(book_file()).unwrap().contains(TOKEN));
}

#[test]
fn a_merge_on_githubs_page_is_finished_here_and_never_over_unsaved_changes() {
    let (_held, s, path) = on_github();
    let dir = Path::new(&path);
    let a = chat(&path, "Rename the game");
    save(&tree(&a).folder(), "GAME.md", "# A better game\n", "Rename");
    open(&a.pull_work().unwrap(), "", "", false).unwrap();
    write(dir, "GAME.md", "# Half an idea\n");
    s.merge_there(1);
    watch(&path);
    let v = look(&path, &Which::Number(1, None), false).unwrap();
    assert_eq!((say(&v, "state"), say(&v, "say")), ("merged".into(), "Merged into main".into()), "{v}");
    assert_eq!(fs::read_to_string(dir.join("GAME.md")).unwrap(), "# Half an idea\n", "the user's own edit is untouched");
    assert_eq!(head(dir, "refs/remotes/origin/main"), head(&s.bare("tester/my-game"), "main"), "GitHub's main is known here");
    assert_ne!(head(dir, "main"), head(dir, "refs/remotes/origin/main"));
    // a new chat starts from GitHub's newer main all the same, and counts its own work only
    let b = chat(&path, "Next thing");
    let t = tree(&b);
    assert_eq!(fs::read_to_string(t.folder().join("GAME.md")).unwrap(), "# A better game\n");
    assert_eq!((t.base.as_str(), chat_tree::status(&t)["ahead"].as_u64()), ("main", Some(0)));
    assert!(!git_ok(&t.folder(), &["rev-parse", "--abbrev-ref", "@{upstream}"]), "its branch is not set to push to main");
    // told what is in the way when merging from here
    save(&t.folder(), "GAME.md", "# The best game\n", "Best");
    open(&b.pull_work().unwrap(), "", "", false).unwrap();
    let v = merge(&path, &Which::Branch(&t.branch), How { anyway: true, ..How::default() }, None).unwrap();
    assert_eq!(say(&v, "note"), "main in the project's folder is not up to date yet. The project's folder has changes in the way that aren't committed: GAME.md. Commit or undo them, then press Pull.");
}

#[test]
fn secrets_someone_elses_repository_and_one_that_cant_be_pushed_to() {
    let (_held, s, path) = on_github();
    let a = chat(&path, "keys");
    save(&tree(&a).folder(), ".env", "KEY=1\n", "Oops");
    let why = open(&a.pull_work().unwrap(), "", "", false).unwrap_err();
    assert!(why.contains("may hold secrets: .env") && s.pulls.lock().unwrap().is_empty(), "{why}");
    assert!(!git_ok(&s.bare("tester/my-game"), &["rev-parse", "--verify", "--quiet", &tree(&a).branch]));

    // cloned from a team's repository: seen by other people, so the first one is the user's own press
    let clone = |at: &str| {
        fs::create_dir_all(s.repos.join(at.split('/').next().unwrap())).unwrap();
        let path = crate::github::tests::project(&s);
        sh_git(&s.repos, &["clone", "-q", "--bare", &path, &format!("{at}.git")]);
        sh_git(Path::new(&path), &["remote", "add", "origin", &format!("{}/{at}.git", s.url)]);
        path
    };
    let team = clone("team/site");
    let b = chat(&team, "banner");
    save(&tree(&b).folder(), "banner.txt", "hi\n", "Banner");
    let why = open(&b.pull_work().unwrap(), "Banner", "", false).unwrap_err();
    assert!(why.starts_with("team/site belongs to team, so the first pull request there is the user's to send"), "{why}");
    assert!(s.pulls.lock().unwrap().is_empty());
    let v = b.pull_api("pull", &json!({}));
    assert_eq!((v["ok"].as_bool(), v["pull"]["repo"].as_str()), (Some(true), Some("team/site")), "{v}");
    save(&tree(&b).folder(), "banner.txt", "hello\n", "Hello");
    assert_eq!(open(&b.pull_work().unwrap(), "Banner", "", false).unwrap()["number"], 1, "from then on its AI may");

    // one the account can only read: kept in Fridae, and why
    let read_only = clone("stranger/lib");
    let c = chat(&read_only, "patch");
    save(&tree(&c).folder(), "patch.txt", "x\n", "Patch");
    let v = open(&c.pull_work().unwrap(), "Patch", "", false).unwrap();
    assert_eq!((say(&v, "repo"), say(&v, "note")), (String::new(), "The connected GitHub account can't send branches to stranger/lib.".into()), "{v}");
    // and what strangers propose there is not listed: nothing of it can be merged from here
    s.pulls.lock().unwrap().push(StubPull { at: "stranger/lib".into(), head: "main".into(), base: "main".into(), n: 9, title: "Theirs".into(), state: "OPEN".into(), by: "someone".into(), ..StubPull::default() });
    let all = list(&read_only, true);
    assert_eq!((all["open"].as_u64(), say(&all["pulls"][0], "title")), (Some(1), "Patch".into()), "{all}");
}

#[test]
fn a_folder_linked_to_a_repository_with_another_history_never_sends_its_own_there() {
    let (_held, s, path) = on_github();
    // the project's notes, linked to the repository its source is in
    let notes = crate::github::tests::project(&s);
    sh_git(Path::new(&notes), &["commit", "-q", "--amend", "-m", "Private notes"]);
    sh_git(Path::new(&notes), &["remote", "add", "origin", &format!("{}/tester/my-game.git", s.url)]);
    let a = chat(&notes, "plans");
    save(&tree(&a).folder(), "plans.md", "secret plans\n", "Plans");
    let v = open(&a.pull_work().unwrap(), "Plans", "", true).unwrap();
    assert_eq!((say(&v, "repo"), say(&v, "note")), (String::new(), "tester/my-game on GitHub doesn't hold this project's history, so its pull requests stay in Fridae.".into()), "{v}");
    let bare = s.bare("tester/my-game");
    assert_eq!(sh_git(&bare, &["for-each-ref", "--format=%(refname)"]), "refs/heads/main", "nothing went up");
    assert!(!git_ok(&bare, &["cat-file", "-e", &head(Path::new(&notes), "main")]) && s.pulls.lock().unwrap().is_empty());
    // nor by the way older pages ask for it
    crate::github::pull_request(&notes, &tree(&a).branch, "main", "Plans", "");
    let last = crate::github::tests::finished(&notes);
    assert_eq!((last["ok"].as_bool(), last["text"].as_str().is_some_and(|t| t.starts_with("Nothing was sent. tester/my-game on GitHub doesn't hold"))), (Some(false), true), "{last}");
    assert_eq!(sh_git(&bare, &["for-each-ref", "--format=%(refname)"]), "refs/heads/main");
    merge(&notes, &Which::Number(1, Some("")), How::default(), None).unwrap();
    assert!(Path::new(&notes).join("plans.md").exists() && !Path::new(&path).join("plans.md").exists());
    // the source's own requests are still listed there, and one can be merged: the notes take nothing from it
    let b = chat(&path, "source");
    save(&tree(&b).folder(), "source.txt", "x\n", "Source");
    open(&b.pull_work().unwrap(), "Source", "", false).unwrap();
    let all = list(&notes, true);
    assert_eq!((all["open"].as_u64(), say(&all["pulls"][0], "title")), (Some(1), "Source".into()), "{all}");
    // with one of its own by the same number, which is meant has to be said
    let c = chat(&notes, "more plans");
    save(&tree(&c).folder(), "more.md", "more\n", "More");
    let own = open(&c.pull_work().unwrap(), "More", "", false).unwrap();
    book(|all| {
        all.retain(|p| p.title != "Plans");
        all.iter_mut().filter(|p| p.title == "More").for_each(|p| p.number = 1);
    });
    assert_eq!(own["repo"], "");
    assert!(merge(&notes, &Which::Number(1, None), How::default(), None).unwrap_err().starts_with("There are two open requests #1: one on tester/my-game, one kept in Fridae."));
    let v = merge(&notes, &Which::Number(1, Some("tester/my-game")), How { anyway: true, ..How::default() }, None).unwrap();
    assert_eq!((say(&v, "state"), say(&v, "note")), ("merged".into(), String::new()), "{v}");
    assert!(!git_ok(Path::new(&notes), &["rev-parse", "--verify", "--quiet", "refs/remotes/origin/main"]), "its repository did not take the source's history in");
}

#[test]
fn a_rebased_branch_goes_over_what_fridae_sent_and_never_over_someone_elses_commits() {
    let (_held, s, path) = on_github();
    let bare = s.bare("tester/my-game");
    let a = chat(&path, "rework");
    let t = tree(&a);
    save(&t.folder(), "a.txt", "1\n", "First try");
    open(&a.pull_work().unwrap(), "", "", false).unwrap();
    sh_git(&t.folder(), &["commit", "-q", "--amend", "-m", "Better words"]);
    open(&a.pull_work().unwrap(), "", "", false).unwrap();
    assert_eq!(head(&bare, &t.branch), head(&t.folder(), "HEAD"));
    // a commit made on GitHub's page
    let theirs = sh_git(&bare, &["commit-tree", &format!("{}^{{tree}}", t.branch), "-p", &t.branch, "-m", "Theirs"]);
    sh_git(&bare, &["update-ref", &format!("refs/heads/{}", t.branch), &theirs]);
    sh_git(&t.folder(), &["commit", "-q", "--amend", "-m", "Again"]);
    for fetched in [false, true] {
        // (knowing of them is not having them: a fetch, by anyone, changes nothing)
        if fetched { sh_git(Path::new(&path), &["fetch", "-q", &bare.display().to_string(), "+refs/heads/*:refs/remotes/origin/*"]); }
        let why = open(&a.pull_work().unwrap(), "", "", false).unwrap_err();
        assert!(why.contains("GitHub has commits on fridae/rework that this copy doesn't have"), "{why}");
        assert_eq!(head(&bare, &t.branch), theirs, "theirs is still there");
    }
    // brought in, all of it goes
    sh_git(&t.folder(), &["merge", "-q", "--no-edit", "--allow-unrelated-histories", "refs/remotes/origin/fridae/rework"]);
    open(&a.pull_work().unwrap(), "", "", false).unwrap();
    assert!(git_ok(&bare, &["merge-base", "--is-ancestor", &theirs, &t.branch]));
    // closed and its branch deleted there: it can be opened again
    close(&path, &Which::Branch(&t.branch)).unwrap();
    sh_git(&bare, &["update-ref", "-d", &format!("refs/heads/{}", t.branch)]);
    save(&t.folder(), "a.txt", "2\n", "Second try");
    assert_eq!(open(&a.pull_work().unwrap(), "", "", false).unwrap()["number"], 2);
}

#[test]
fn another_computers_branch_of_the_same_name_is_left_alone() {
    let (_held, s, path) = on_github();
    let bare = s.bare("tester/my-game");
    let theirs = sh_git(&bare, &["commit-tree", "main^{tree}", "-p", "main", "-m", "Theirs"]);
    sh_git(&bare, &["update-ref", "refs/heads/fridae/rework", &theirs]);
    let a = chat(&path, "rework");
    save(&tree(&a).folder(), "a.txt", "1\n", "Mine");
    let v = open(&a.pull_work().unwrap(), "Mine", "", false).unwrap();
    assert_eq!((say(&v, "branch"), tree(&a).branch), ("fridae/rework-2".into(), "fridae/rework-2".into()), "{v}");
    assert_eq!((head(&bare, "fridae/rework"), head(&bare, "fridae/rework-2")), (theirs, head(&tree(&a).folder(), "HEAD")));
    assert_eq!(a.pull_api("pull_state", &json!({}))["state"]["pull"]["number"], 1);
    // once this computer knows of it, a new chat doesn't take the name in the first place
    sh_git(Path::new(&path), &["update-ref", "refs/remotes/origin/fridae/doors", "main"]);
    assert_eq!(tree(&chat(&path, "doors")).branch, "fridae/doors-2");
}

#[test]
fn a_merge_leaves_what_others_did_since_and_never_takes_the_chats_work_back() {
    let (_held, s, path) = on_github();
    let (dir, bare) = (Path::new(&path), s.bare("tester/my-game"));
    // someone goes on from the merged branch: it stays
    let a = chat(&path, "one");
    save(&tree(&a).folder(), "one.txt", "1\n", "One");
    open(&a.pull_work().unwrap(), "", "", false).unwrap();
    s.merge_there(1);
    let more = sh_git(&bare, &["commit-tree", "fridae/one^{tree}", "-p", "fridae/one", "-m", "A follow-up"]);
    sh_git(&bare, &["update-ref", "refs/heads/fridae/one", &more]);
    watch(&path);
    assert_eq!((head(&bare, "fridae/one"), brief(&path, "fridae/one")["state"].clone()), (more, json!("merged")));
    // a commit of the user's own on main that GitHub doesn't have: main stays, the chat's files don't go
    let b = chat(&path, "two");
    save(&tree(&b).folder(), "two.txt", "2\n", "Two");
    open(&b.pull_work().unwrap(), "", "", false).unwrap();
    save(dir, "mine.txt", "mine\n", "My own");
    let v = merge(&path, &Which::Branch("fridae/two"), How { anyway: true, ..How::default() }, None).unwrap();
    assert_eq!(say(&v, "note"), "main in the project's folder has commits GitHub doesn't, so it was left as it is.");
    assert!(tree(&b).folder().join("two.txt").exists() && !tree(&b).folder().join("mine.txt").exists());
    assert_eq!((head(&tree(&b).folder(), "HEAD"), chat_tree::status(&tree(&b))["ahead"].as_u64()), (head(&bare, "main"), Some(0)), "it starts from GitHub's main, with nothing of its own yet");
    sh_git(dir, &["reset", "-q", "--hard", "refs/remotes/origin/main"]);
    // GitHub can't be reached right after the merge: nothing moves until the merge is here
    let c = chat(&path, "three");
    save(&tree(&c).folder(), "three.txt", "3\n", "Three");
    open(&c.pull_work().unwrap(), "", "", false).unwrap();
    let was = head(&tree(&c).folder(), "HEAD");
    let web = std::mem::replace(&mut crate::github::STAND_IN.lock().unwrap().as_mut().unwrap().web, "http://127.0.0.1:9".into());
    let v = merge(&path, &Which::Branch("fridae/three"), How { anyway: true, ..How::default() }, None).unwrap();
    assert!(say(&v, "note").starts_with("The project here doesn't have the merge yet; Fridae tries again in a few minutes."), "{v}");
    settle(&path, &tree(&c));
    assert_eq!(head(&tree(&c).folder(), "HEAD"), was);
    assert!(!dir.join("three.txt").exists());
    crate::github::STAND_IN.lock().unwrap().as_mut().unwrap().web = web;
    watch(&path);
    assert_eq!((head(dir, "main"), head(&tree(&c).folder(), "HEAD")), (head(&bare, "main"), head(&bare, "main")), "brought home at the next look");
    // busy when it was merged: it goes on from the merge at its next message
    let d = chat(&path, "four");
    save(&tree(&d).folder(), "four.txt", "4\n", "Four");
    open(&d.pull_work().unwrap(), "", "", false).unwrap();
    d.set_idle_state_for_test(false);
    merge(&path, &Which::Branch("fridae/four"), How { anyway: true, ..How::default() }, None).unwrap();
    assert_ne!(head(&tree(&d).folder(), "HEAD"), head(dir, "main"));
    d.set_idle_state_for_test(true);
    assert!(d.ready_tree("go on"));
    assert_eq!(head(&tree(&d).folder(), "HEAD"), head(dir, "main"));
}

#[test]
fn a_merge_that_github_refuses_is_said_once_and_not_tried_again() {
    let (_held, s, path) = on_github();
    let a = chat(&path, "queue");
    save(&tree(&a).folder(), "a.txt", "1\n", "A");
    open(&a.pull_work().unwrap(), "", "", false).unwrap();
    let run = |status: &str, conclusion: &str| vec![json!({"__typename": "CheckRun", "name": "tests", "status": status, "conclusion": conclusion})];
    *s.checks.lock().unwrap() = run("IN_PROGRESS", "");
    merge(&path, &Which::Number(1, None), How { when_ready: true, ..How::default() }, None).unwrap();
    *s.checks.lock().unwrap() = run("COMPLETED", "SUCCESS");
    *s.refuses.lock().unwrap() = "Repository rule violations found\n\nChanges must be made through the merge queue\n\n".into();
    for _ in 0..3 { watch(&path); }
    assert_eq!(s.asked("/repos/tester/my-game/pulls/1/merge").len(), 1, "asked once");
    let v = look(&path, &Which::Number(1, None), true).unwrap();
    assert_eq!((v["auto"].as_bool(), say(&v, "held")), (Some(false), "GitHub didn't merge it: Repository rule violations found. Changes must be made through the merge queue".into()), "{v}");
    assert_eq!(brief(&path, &tree(&a).branch)["held"], v["held"]);
    s.refuses.lock().unwrap().clear();
    merge(&path, &Which::Number(1, None), How::default(), None).unwrap();
    assert_eq!(brief(&path, &tree(&a).branch)["held"], "");
}

#[test]
fn an_answer_from_before_it_was_closed_does_not_open_a_request_again() {
    let (_held, s, path) = on_github();
    let a = chat(&path, "axe");
    save(&tree(&a).folder(), "axe.txt", "1\n", "Axe");
    open(&a.pull_work().unwrap(), "", "", false).unwrap();
    assert_eq!(say(&close(&path, &Which::Number(1, None)).unwrap(), "said"), "Closed #1. Its branch stays.");
    let there = |updated: &str| {
        (s.pulls.lock().unwrap()[0].state, s.pulls.lock().unwrap()[0].updated) = ("OPEN".into(), updated.into());
        let v = list(&path, true);
        (v["open"].as_u64().unwrap(), say(&v["pulls"][0], "state"), say(&brief(&path, &tree(&a).branch), "state"))
    };
    assert_eq!(there("2026-12-22T09:19:59Z"), (0, "closed".into(), "closed".into()), "GitHub wrote this before the close");
    assert_eq!(there("2026-12-22T09:21:00Z"), (1, "open".into(), "open".into()), "opened again on GitHub's page");
}

#[test]
fn from_a_copy_of_someone_elses_project_only_the_chats_own_commits_are_proposed() {
    let (_held, s, path) = on_github();
    let dir = Path::new(&path);
    // origin is where the project came from, and has gone on since; the user's own copy is the remote "github"
    sh_git(dir, &["remote", "rename", "origin", "github"]);
    sh_git(dir, &["remote", "add", "origin", "https://github.com/upstream/game.git"]);
    fs::write(crate::github::folder().join("targets.json"), json!({&path: {"repo": "tester/my-game", "remote": "github"}}).to_string()).unwrap();
    let theirs = sh_git(dir, &["commit-tree", "main^{tree}", "-p", "main", "-m", "Upstream"]);
    sh_git(dir, &["update-ref", "refs/remotes/origin/main", &theirs]);
    let a = chat(&path, "axe");
    save(&tree(&a).folder(), "axe.txt", "1\n", "Axe");
    let v = open(&a.pull_work().unwrap(), "", "", false).unwrap();
    assert_eq!((v["number"].as_u64(), say(&v, "repo")), (Some(1), "tester/my-game".into()), "{v}");
    assert_eq!(sh_git(&s.bare("tester/my-game"), &["log", "--format=%s", "main..fridae/axe"]), "Axe");
}

#[test]
fn a_rebase_under_way_a_copy_from_an_older_main_and_a_rewritten_branch() {
    let (_held, _s, path) = on_github();
    let dir = Path::new(&path);
    // GitHub's main is ahead of the project's: a chat moved into a copy keeps the commit its edits are on
    let ahead = sh_git(dir, &["commit-tree", "main^{tree}", "-p", "main", "-m", "Newer"]);
    sh_git(dir, &["update-ref", "refs/remotes/origin/main", &ahead]);
    write(dir, "draft.txt", "draft\n");
    let (copy, from) = chat_tree::copy_for_chat(dir, "moved").unwrap();
    assert_eq!((head(&copy.folder(), "HEAD"), from, copy.folder().join("draft.txt").exists()), (head(dir, "main"), head(dir, "main"), true));
    assert_eq!(head(&tree(&chat(&path, "new")).folder(), "HEAD"), ahead, "a new one starts from the newest");
    fs::remove_file(dir.join("draft.txt")).unwrap();
    sh_git(dir, &["update-ref", "-d", "refs/remotes/origin/main"]);
    // kept here, for the rest: a request is not merged because its branch was wound back for a moment
    crate::github::disconnect();
    sh_git(dir, &["remote", "remove", "origin"]);
    fs::write(crate::github::folder().join("targets.json"), "{}").unwrap();
    let a = chat(&path, "conflict");
    save(&tree(&a).folder(), "GAME.md", "# Theirs\n", "Theirs");
    open(&a.pull_work().unwrap(), "", "", false).unwrap();
    sh_git(&tree(&a).folder(), &["reset", "-q", "--soft", "main"]);
    assert_eq!(list(&path, false)["open"], 1);
    sh_git(&tree(&a).folder(), &["commit", "-q", "-m", "In one go"]);
    open(&a.pull_work().unwrap(), "", "", false).unwrap();
    // the user is rebasing main: it is not moved under them
    let b = chat(&path, "other");
    save(&tree(&b).folder(), "other.txt", "x\n", "Other");
    let v = open(&b.pull_work().unwrap(), "", "", false).unwrap();
    sh_git(dir, &["checkout", "-q", "-b", "side"]);
    save(dir, "GAME.md", "# Side\n", "Side");
    sh_git(dir, &["checkout", "-q", "main"]);
    save(dir, "GAME.md", "# Main\n", "Main");
    assert!(!git_ok(dir, &["rebase", "side"]));
    let was = head(dir, "refs/heads/main");
    let why = merge(&path, &Which::Number(v["number"].as_u64().unwrap(), None), How::default(), None).unwrap_err();
    assert_eq!(why, "The project's folder is in the middle of a rebase of main. Finish that first, then merge.");
    assert_eq!(head(dir, "refs/heads/main"), was);
    sh_git(dir, &["rebase", "--abort"]);
    merge(&path, &Which::Number(v["number"].as_u64().unwrap(), None), How::default(), None).unwrap();
    // a chat whose worktree went with its merge has nothing to compact: its next message starts from a hand-over
    b.set_tree_for_test(None, false);
    b.wait_for_fresh_tree_for_test("s1");
    assert!(b.compact("before_send").unwrap_err().contains("nothing to compact"));
}

#[test]
fn others_requests_are_listed_and_a_fork_keeps_its_branch() {
    let (_held, s, path) = on_github();
    let dir = Path::new(&path);
    let bare = s.bare("tester/my-game");
    let work = s.repos.parent().unwrap().join(format!("other-{}", paths::random_hex(2)));
    sh_git(&s.repos, &["clone", "-q", &bare.display().to_string(), &work.display().to_string()]);
    sh_git(&work, &["checkout", "-q", "-b", "fridae/import"]);
    save(&work, "import.txt", "x\n", "Import");
    sh_git(&work, &["push", "-q", "origin", "fridae/import"]);
    s.pulls.lock().unwrap().push(StubPull { at: "tester/my-game".into(), head: "fridae/import".into(), base: "main".into(), n: 7, title: "Import".into(), body: "Hello".into(), state: "OPEN".into(), by: "veedae".into(), fork: true, ..StubPull::default() });
    let all = list(&path, true);
    let v = &all["pulls"][0];
    assert_eq!((all["open"].as_u64(), v["number"].as_u64(), say(v, "author"), say(v, "chat")), (Some(1), Some(7), "veedae".into(), String::new()), "{all}");
    // it can wait for its checks like one of the user's own, and a chat's branch of the same name is not touched
    let mine = chat(&path, "import");
    let mine = tree(&mine);
    assert_eq!(mine.branch, "fridae/import");
    *s.checks.lock().unwrap() = vec![json!({"__typename": "CheckRun", "name": "tests", "status": "QUEUED", "conclusion": null})];
    assert_eq!(merge(&path, &Which::Number(7, None), How { when_ready: true, ..How::default() }, None).unwrap()["auto"], true);
    assert_eq!(brief(&path, "fridae/import"), Value::Null, "not that branch's request");
    s.checks.lock().unwrap().clear();
    watch(&path);
    let v = look(&path, &Which::Number(7, None), true).unwrap();
    assert_eq!((say(&v, "state"), dir.join("import.txt").exists()), ("merged".into(), true), "{v}");
    assert!(!mine.folder().join("import.txt").exists());
    assert!(git_ok(&bare, &["rev-parse", "--verify", "--quiet", "fridae/import"]), "a fork's branch is its owner's");
}

#[test]
fn a_chats_ai_opens_reads_and_merges_with_the_tool() {
    let _turn = testing::serial();
    let (_held, s, path) = on_github();
    let a = chat(&path, "Tidy up");
    a.set_last_ask_for_test(agents::Ask { full: true, ..Default::default() });
    a.set_running_for_test(true);
    let call = |args: Value| testing::call(&a, "pull_request", args);
    // nothing yet
    let (code, why) = testing::err(&call(json!({"action": "open", "title": "Tidy"})));
    assert_eq!(code, "pull_request_failed");
    assert!(why.contains("There is nothing on fridae/tidy-up that main doesn't have yet"), "{why}");
    save(&tree(&a).folder(), "tidy.txt", "x\n", "Tidy");
    let v = testing::ok(&call(json!({"action": "open", "title": "Tidy the shop", "body": "Moved things."})));
    assert_eq!((v["number"].as_u64(), v["url"].as_str(), v["keptIn"].as_str(), v["result"].as_str()), (Some(1), Some(format!("{}/tester/my-game/pull/1", s.url).as_str()), Some("tester/my-game"), Some("Opened pull request #1 on tester/my-game.")), "{v}");
    // reworded
    testing::ok(&call(json!({"action": "open", "title": "Tidy the whole shop"})));
    let there = s.pulls.lock().unwrap()[0].clone();
    assert_eq!((there.title.as_str(), there.body.as_str()), ("Tidy the whole shop", "Moved things."), "an empty description leaves the one there");
    *s.checks.lock().unwrap() = vec![json!({"__typename": "CheckRun", "name": "tests", "status": "COMPLETED", "conclusion": "FAILURE"})];
    let v = testing::ok(&call(json!({"action": "status"})));
    assert_eq!((v["stands"].as_str(), v["failedChecks"].clone()), (Some("1 check failed"), json!(["tests"])));
    assert_eq!(testing::ok(&call(json!({"action": "list"})))["pulls"][0]["title"], "Tidy the whole shop");
    let (_, why) = testing::err(&call(json!({"action": "merge"})));
    assert_eq!(why, "1 check failed on #1: tests.");
    let v = testing::ok(&call(json!({"action": "merge", "anyway": true})));
    assert_eq!((v["state"].as_str(), v["result"].as_str()), (Some("merged"), Some("Merged #1 into main.")), "{v}");
    assert_eq!(head(&tree(&a).folder(), "HEAD"), head(Path::new(&path), "main"), "its own worktree moved on although its turn runs");
    // a helper has nothing of its own to open
    a.set_tree_for_test(Some(tree(&a)), true);
    assert_eq!(testing::err(&call(json!({"action": "open"}))).1, "A helper's work goes into its lead's pull request.");
}

#[test]
fn a_job_in_its_own_checkout_and_a_branch_in_the_projects_folder_can_be_proposed() {
    let (_held, _s, path) = alone();
    let dir = Path::new(&path);
    // the project's folder, on main: what to do is said
    let a = Agent::detached_for_test(&format!("c-pull-{}", paths::random_hex(3)), Some(&path));
    let why = a.pull_work().unwrap_err();
    assert!(why.contains("on main, which other chats share") && why.contains("git switch -c <name>"), "{why}");
    // on a branch there: only what was committed goes, other chats' edits don't
    sh_git(dir, &["switch", "-q", "-c", "fix-doors"]);
    save(dir, "doors.txt", "open\n", "Doors");
    write(dir, "someone-elses.txt", "not mine\n");
    let w = a.pull_work().unwrap();
    assert_eq!((w.branch.as_str(), w.base.as_str(), w.own), ("fix-doors", "main", false));
    let v = open(&w, "Doors", "", false).unwrap();
    assert_eq!((v["files"].as_u64(), v["commits"].as_u64()), (Some(1), Some(1)), "{v}");
    assert!(dir.join("someone-elses.txt").exists());
    sh_git(dir, &["switch", "-q", "main"]);
    // a queued job's checkout: its project, its branch, and all it left there
    let (branch, folder) = crate::task_queue::create_task_worktree(dir, "tsk_pull1").unwrap();
    write(Path::new(&folder), "job.txt", "done\n");
    let job = Agent::detached_for_test(&format!("c-pull-{}", paths::random_hex(3)), Some(&folder));
    let w = job.pull_work().unwrap();
    assert_eq!((w.branch.as_str(), w.base.as_str(), w.project.as_str()), (branch.as_str(), "main", path.as_str()), "by the path the project is registered under");
    let v = open(&w, "Job", "", false).unwrap();
    assert_eq!((v["number"].as_u64(), v["files"].as_u64()), (Some(2), Some(1)), "{v}");
}

#[test]
fn chats_are_told_to_go_through_a_request_unless_the_user_chose_direct() {
    let (_held, _s, path) = alone();
    let a = chat(&path, "Shop");
    let here = tree(&a).folder().display().to_string();
    let told = |a: &Agent, project: &str| a.prompt_for_test(project);
    let text = told(&a, &path);
    assert!(text.contains("THIS CHAT HAS ITS OWN GIT WORKTREE") && text.contains(&here));
    assert!(text.contains("WORK REACHES `main` THROUGH A PULL REQUEST") && text.contains("without\n  being asked"), "{text}");
    assert!(!text.contains("Commit to git only when the user asks") && !text.contains("{git}") && !text.contains("{base}"));
    // in the project's own folder
    let b = Agent::detached_for_test(&format!("c-pull-{}", paths::random_hex(3)), Some(&path));
    let text = told(&b, &path);
    assert!(text.contains("work reaches the main branch through a pull request (the Fridae tool `pull_request`)") && !text.contains("WORK REACHES"), "{text}");
    // a job's checkout, and a helper in its lead's
    let (branch, folder) = crate::task_queue::create_task_worktree(Path::new(&path), "tsk_pull2").unwrap();
    let job = Agent::detached_for_test(&format!("c-pull-{}", paths::random_hex(3)), Some(&folder));
    let text = told(&job, &folder);
    assert!(text.contains("THIS JOB HAS ITS OWN GIT WORKTREE") && text.contains(&format!("`{branch}`, made from `main`")), "{text}");
    a.set_tree_for_test(Some(tree(&a)), true);
    a.set_parent_for_test(Some("c-lead"));
    let text = told(&a, &path);
    assert!(text.contains("Your lead commits this work and opens its pull request") && !text.contains("WORK REACHES"), "{text}");
}

/// The date `days` after 1970-01-01, as GitHub writes it.
fn civil(days: u64) -> String {
    let (mut y, mut d) = (1970, days);
    let leap = |y: u64| y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    while d >= 365 + leap(y) as u64 { d -= 365 + leap(y) as u64; y += 1; }
    let mut m = 0;
    for len in [31, 28 + leap(y) as u64, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] { m += 1; if d < len { break; } d -= len; }
    format!("{y}-{m:02}-{:02}", d + 1)
}

#[test]
fn times_and_steps_read_as_github_means_them() {
    assert_eq!(utc_seconds("2026-12-22T08:31:20Z"), Some(1797928280));
    assert_eq!((utc_seconds("1970-01-01T00:00:00Z"), utc_seconds("2024-02-29T12:00:00Z"), utc_seconds("soon")), (Some(0), Some(1709208000), None));
    let c = |done: usize, total: usize, failed: &[&str]| Checks { done, total, failed: failed.iter().map(|s| s.to_string()).collect(), unread: false };
    let step = |mergeable: &str, review: &str, c: &Checks, sent: bool| { let (a, b) = step_of("open", false, mergeable, review, c, sent, "main"); (a, b) };
    assert_eq!(step("MERGEABLE", "", &c(5, 5, &[]), false), ("ready", "All 5 checks passed".into()));
    assert_eq!(step("MERGEABLE", "", &c(1, 1, &[]), false), ("ready", "Its check passed".into()));
    assert_eq!(step("MERGEABLE", "", &c(0, 0, &[]), true).0, "waiting", "checks take a moment to appear");
    assert_eq!(step("MERGEABLE", "", &c(0, 0, &[]), false), ("ready", "Ready to merge".into()));
    assert_eq!(step("UNKNOWN", "", &c(2, 2, &[]), false).0, "waiting");
    assert_eq!(step("CONFLICTING", "", &c(1, 2, &["x"]), false).0, "conflicts", "what blocks it first");
    assert_eq!(step("MERGEABLE", "", &c(1, 3, &["x"]), false), ("failing", "1 check failed".into()));
    assert_eq!(step("MERGEABLE", "CHANGES_REQUESTED", &c(2, 2, &[]), false).0, "changes");
    assert_eq!(step("MERGEABLE", "REVIEW_REQUIRED", &c(2, 2, &[]), false).0, "review");
    assert_eq!(step_of("open", true, "MERGEABLE", "", &c(0, 0, &[]), false, "main").0, "draft");
    // two minutes after a push with no check in sight: ready where none ever run, not yet where they do
    let at = now() - 120;
    let days = at / 86_400;
    let node = json!({"number": 1, "state": "OPEN", "mergeable": "MERGEABLE", "baseRefName": "main", "updatedAt": format!("{}T{:02}:{:02}:{:02}Z", civil(days), at % 86_400 / 3_600, at % 3_600 / 60, at % 60)});
    assert_eq!((say(&from_github(&node, "a/b", false, CHECKS_APPEAR), "step"), say(&from_github(&node, "a/b", false, CHECKS_APPEAR_LATE), "step")), ("ready".into(), "waiting".into()));
}

#[test]
fn a_yes_that_waits_for_checks_is_for_the_commit_the_user_saw() {
    let (_held, s, path) = on_github();
    let a = chat(&path, "Lamps");
    save(&tree(&a).folder(), "lamp.txt", "x\n", "Lamp");
    let running = || vec![json!({"__typename": "CheckRun", "name": "tests", "status": "QUEUED", "conclusion": null})];
    let head_of = |v: &Value| v["head"].as_str().unwrap().to_string();
    let first = head_of(&open(&a.pull_work().unwrap(), "Lamps", "", false).unwrap());
    *s.checks.lock().unwrap() = running();
    let how = How { when_ready: true, ..How::default() };
    assert_eq!(merge_only(&path, &Which::Number(1, None), how, None, &first).unwrap()["auto"], true);
    // a push past Fridae's own tool
    save(&tree(&a).folder(), "more.txt", "x\n", "More");
    let bare = s.bare("tester/my-game");
    sh_git(&tree(&a).folder(), &["push", "-q", &bare.display().to_string(), &format!("HEAD:refs/heads/{}", tree(&a).branch)]);
    s.checks.lock().unwrap().clear();
    watch(&path);
    let v = look(&path, &Which::Number(1, None), true).unwrap();
    assert_eq!((say(&v, "state"), v["auto"].clone(), say(&v, "held")), ("open".into(), json!(false), NEWER.to_string()), "{v}");
    assert!(merge_only(&path, &Which::Number(1, None), how, None, &first).unwrap_err().contains(NEWER));
}
