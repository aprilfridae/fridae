use super::*;
use crate::manager::{self, NEEDS, STOPPED, Start, WAITING, WORKING, tests::Rig};
use crate::app_mcp::{drop_chat, tools::testing::*};
use crate::agents;

/// What is linked, until the test is over.
struct Linked;
impl Linked { fn to(all: &[Server]) -> Linked { *lock(&FOR_TEST) = all.to_vec(); Linked } }
impl Drop for Linked { fn drop(&mut self) { lock(&FOR_TEST).clear(); } }
fn srv(id: &str, online: bool) -> Server { Server { id: id.into(), name: format!("box-{id}"), online, here: false } }
fn me() -> Server { Server { id: paired::local_node_id(), name: "this-server".into(), online: true, here: true } }
fn job(title: &str) -> Start { Start { title: title.into(), message: format!("Do {title}."), ..Default::default() } }

#[test]
fn of_several_servers_the_one_that_can_do_it_is_picked_and_never_this_desktop() {
    let (a, b) = (srv("a", true), srv("b", true));
    let off = srv("off", false);
    assert_eq!(pick(&[a.clone(), b.clone()], |s| Some(s.id == "b")).unwrap().id, "b", "the one with the project");
    assert_eq!(pick(&[a.clone(), off.clone()], |s| Some(s.id == "off")).unwrap().id, "off", "it has the project, so the job waits for it");
    assert_eq!(pick(&[off.clone(), a.clone()], |s| s.online.then_some(true)).unwrap().id, "a", "the one that is on");
    assert_eq!(pick(&[off.clone()], |_| None).unwrap().id, "off");
    assert_eq!(pick(&[a.clone(), me()], |_| Some(true)).unwrap().id, me().id, "a server does its own work");
    assert_eq!(pick(&[], |_| None), None);
    assert_eq!(named(&[a, b], "BOX-B").unwrap().id, "b");
    assert!(named(&[off], "my-mac").unwrap_err().contains("only on the user's Linux server (box-off)"));
}

#[test]
fn a_new_bot_is_made_on_the_server_for_the_project_of_the_same_name() {
    let said = Mutex::new(Vec::<(String, String, Value)>::new());
    let there = |id: &str, path: &str, body: Option<&Value>| {
        lock(&said).push((id.into(), path.into(), body.cloned().unwrap_or(Value::Null)));
        Some(match path {
            // (what that server itself reaches elsewhere is not on it)
            "/api/projects" => json!({"projects": [{"name": "Site", "path": "/elsewhere/site", "machine": "x"}, {"name": "site", "path": "/srv/site"}]}),
            "/api/manager" => json!({"ok": true, "manager": {"project": "/srv/site", "chat": "c9"}}),
            _ => json!({"ok": true, "chat": "c1", "orders": []}),
        })
    };
    let body = json!({"action": "add", "project": "C:\\Users\\me\\Site", "name": "Scout", "by": "claude"});
    let got = make_on(&[srv("off", false), srv("a", true)], "Site", &body, &there);
    assert_eq!((got["ok"].clone(), got["machine"].clone(), got["manager"]["chat"].clone()), (json!(true), json!("a"), json!("c9")), "{got}");
    let sent = lock(&said).last().unwrap().clone();
    assert_eq!((sent.0.as_str(), sent.1.as_str(), sent.2["project"].clone(), sent.2["name"].clone()), ("a", "/api/manager", json!("/srv/site"), json!("Scout")));
    assert!(!lock(&said).iter().any(|s| s.0 == "off"));

    let got = make_on(&[srv("a", true)], "Other", &body, &there);
    assert!(got["ok"] == false && got["needs_project"] == true && got["server"]["id"] == "a", "{got}");
    let got = make_on(&[srv("off", false)], "Site", &body, &there);
    assert!(got["offline"] == true && got.text("error").contains("can't be reached now"), "{got}");
    let got = make_on(&[srv("a", true)], "Site", &body, &|_, _, _| None);
    assert!(got["offline"] == true, "it went away in the meantime: {got}");

    assert_eq!(master_on(&[srv("off", false), srv("a", true)], &json!({"action": "open"}), &there)["machine"], "a");
    assert_eq!(master_on(&[srv("off", false)], &json!({"action": "open"}), &there)["ok"], false);
}

#[test]
fn without_a_linux_server_bots_and_their_jobs_stay_on_this_computer() {
    // (a linked Windows PC or Mac is no server: `servers` has none then)
    let _s = serial();
    assert!(servers().is_empty() && away().is_none() && may_live_here().is_ok());
    let r = Rig::new("home-none");
    assert!(make(&r.project, &json!({"action": "add"})).is_none() && master(&json!({"action": "open"})).is_none());
    let j = manager::start(&r.project, job("Footer")).unwrap();
    assert!(j.far.is_none() && j.state == WORKING && agents::get(&j.chat).is_some());
    assert!(manager::prompt(&r.chat).contains("else it runs here") && manager::prompt(&r.chat).contains("on another computer too"));
    assert_eq!((for_chat("").unwrap(), for_chat("my-pc").unwrap().as_deref()), (None, Some("my-pc")));
}

#[test]
fn with_a_server_linked_every_job_goes_there_and_waits_while_it_is_off() {
    let _s = serial();
    let r = Rig::new("home-off");
    let old = manager::start(&r.project, job("From before")).unwrap();
    let _l = Linked::to(&[srv("off", false)]);
    let open = agents::agents().len();
    for machine in ["", "box-off", "off"] {
        let j = manager::start(&r.project, Start { machine: machine.into(), ..job(&format!("Footer {machine}")) }).unwrap();
        let f = j.far.clone().expect("it is the server's");
        assert_eq!((f.machine.as_str(), f.asleep, j.state.as_str(), j.chat.as_str()), ("off", true, WAITING, ""), "{machine}");
        assert!(j.waits_for().unwrap().contains("box-off cannot be reached now"));
    }
    // neither this computer nor another desktop, however it is asked for
    for machine in [paired::local_node_id(), crate::chat_relay::local_machine_name(), "my-mac".into()] {
        let e = manager::start(&r.project, Start { machine: machine.clone(), ..job("Header") }).unwrap_err();
        assert!(e.contains("only on the user's Linux server (box-off)"), "{machine}: {e}");
    }
    let mine = crate::app_mcp::test_chat("claude");
    mine.set_project(&r.project);
    let e = manager::start(&r.project, Start { chat: mine.id.clone(), ..job("Go on") }).unwrap_err();
    assert!(e.contains("That chat is on this computer"), "{e}");
    assert_eq!(agents::agents().len(), open + 1, "no chat was started here");
    // what had begun here goes on here, and can be told more
    manager::message_job(&r.project, &old.id, "And the logo.").unwrap();
    assert!(r.job(&old.id).far.is_none() && r.said_to(&old.chat).iter().any(|t| t.contains("logo")));
    drop_chat(&mine);
}

#[test]
fn a_job_that_waited_here_goes_to_a_server_that_is_linked_later() {
    let _s = serial();
    let r = Rig::new("home-later");
    let first = manager::start(&r.project, job("One")).unwrap();
    let next = manager::start(&r.project, Start { after: vec![first.id.clone()], ..job("Two") }).unwrap();
    assert!(next.far.is_none() && next.state == WAITING);
    let _l = Linked::to(&[srv("off", false)]);
    manager::set_job(&r.project, &first.id, STOPPED, None);
    until("it to be the server's", || r.job(&next.id).far.is_some_and(|f| f.machine == "off"));
    assert!(r.job(&next.id).chat.is_empty() && r.job(&next.id).state == WAITING);
}

#[test]
fn a_job_runs_on_the_server_when_it_is_on_and_says_when_the_project_is_missing() {
    let _s = serial();
    let r = Rig::new("home-on");
    let hub = crate::chat_relay::RelayHub::shared();
    let knows = |names: &[&str]| { hub.handle_push(&json!({"machine_name": "box-on", "chats": [], "projects": names.iter().map(|n| json!({"projectId": "p1", "name": n})).collect::<Vec<_>>(), "jobs": []}), Some("server-on")); hub.handle_poll("server-on", 0.0); };
    knows(&["Something else"]);
    let _l = Linked::to(&[Server { name: "box-on".into(), ..srv("server-on", true) }]);
    let e = manager::start(&r.project, job("Footer")).unwrap_err();
    assert!(e.contains("There is no project called") && e.contains("box-on") && !e.contains("start the job here"), "{e}");
    knows(&[&crate::projects::name_of(&r.project)]);
    // (nobody carries it out there: what counts is where it was sent)
    let t = { let p = r.project.clone(); thread::spawn(move || manager::start(&p, job("Footer"))) };
    until("the server to get it", || hub.handle_poll("server-on", 0.05).items("commands").any(|c| c["payload"]["action"] == "job" && c["payload"]["title"] == "Footer"));
    assert!(r.m().jobs.iter().all(|j| j.far.as_ref().is_some_and(|f| f.machine == "server-on")));
    let v = manager::overview(&r.project);
    assert_eq!(v["otherComputers"], json!([{"computer": "box-on", "on": true, "hasProject": true}]), "only the server is offered");
    manager::drop_job(&r.project, &r.m().jobs[0].id);
    let _ = t.join();
    hub.forget_for_test("server-on");
}

#[test]
fn no_bot_is_made_here_and_its_instructions_say_where_it_works() {
    let _s = serial();
    let r = Rig::new("home-told");
    {
        let _l = Linked::to(&[srv("a", true), srv("off", false)]);
        assert!(manager::add_one(&r.project, "Scout home", "", None).unwrap_err().contains("none is made on this computer"));
        let bare = crate::app_mcp::tools::testing::project_dir("home-bare");
        crate::projects::add_with_git(&bare, Some("plain"), false).unwrap();
        assert!(manager::turn_on(&bare).unwrap_err().contains("Bots live on your Linux server (box-a or box-off)"));
        assert_eq!(manager::turn_on(&r.project).unwrap().chat, r.chat, "one that is here already stays");
        let told = manager::prompt(&r.chat);
        assert!(told.contains("every job of yours runs there, never on this computer") && told.contains("`machine` picks one by its name") && !told.contains("else it runs here") && !told.contains("on another computer too"));
        // what it starts beside its jobs goes there too
        assert_eq!(for_chat("").unwrap().as_deref(), Some("a"));
        assert!(for_chat("my-mac").is_err());
        crate::projects::forget(&bare);
    }
    {
        // on the server itself
        let _l = Linked::to(&[me()]);
        assert!(away().is_none() && may_live_here().is_ok() && for_chat("").unwrap().is_none());
        let told = manager::prompt(&r.chat);
        assert!(told.contains("Every job runs here, on the user's Linux server") && !told.contains("{where}") && !told.contains("{far}"));
        let j = manager::start(&r.project, job("Here")).unwrap();
        assert!(j.far.is_none() && j.state != NEEDS && !j.chat.is_empty());
        assert!(manager::start(&r.project, Start { machine: "my-mac".into(), ..job("There") }).is_err());
    }
    assert!(!manager::prompt(&r.chat).contains("{where}"));
}
