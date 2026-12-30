use super::tests::Rig;
use super::*;
use crate::app_mcp::tools::testing::serial;

#[test]
fn request_keeps_lead_jobs_helpers_and_retries_separate_from_a_later_request() {
    let _s = serial();
    let r = Rig::new("request-cost");
    chat_started(&r.chat, true);
    cost::record(&r.chat, &json!({"cost": 0.25}));
    let j = r.start("Build", &[]);
    chat_started(&j.chat, false);
    let helper = agents::new_agent(Some("claude"));
    helper.set_parent_for_test(Some(&j.chat));
    cost::record(&helper.id, &json!({"cost": 0.5, "cost_estimated": true}));
    agents::remove_agent(&helper.id);
    chat_ended(&j.chat, &Outcome::Failed, "failed");
    chat_started(&r.chat, true);
    let next = r.start("Other", &[]);
    chat_started(&j.chat, false);
    cost::record(&j.chat, &json!({"cost": null}));
    let m = r.m();
    let v = m.json();
    let b = &v["jobs"][0]["cost"];
    assert_eq!(b["attempts"].as_array().unwrap().len(), 2);
    assert_eq!(b["total"]["estimated"], 0.5);
    assert_eq!(b["total"]["unknown"], 1);
    assert_ne!(b["request"], v["jobs"][1]["cost"]["request"]);
    assert_eq!(v["requests"][0]["total"]["reported"], 0.25);
    assert_eq!(v["requests"][0]["total"]["estimated"], 0.5);
    assert_eq!(v["requests"][1]["total"]["turns"], 0);
    let saved: Manager = serde_json::from_value(json!(m)).unwrap();
    assert_eq!(saved.json()["requests"], v["requests"]);
    assert_eq!(r.job(&next.id).state, WORKING);
}

#[test]
fn a_limit_holds_only_new_work_and_relaxing_it_releases_the_queue() {
    let _s = serial();
    let r = Rig::new("job-limits");
    let set =
        |limits: Value| api_post(&json!({"project":r.project,"action":"limits","limits":limits}));
    assert_eq!(set(json!({"attempts":1}))["ok"], true);
    let first = r.start("Build", &[]);
    let second = r.start("Package", &[]);
    assert_eq!(r.job(&first.id).state, WORKING);
    assert_eq!(second.state, WAITING);
    assert!(second.note.contains("attempt"));
    cost::record(&first.chat, &json!({"cost":0.8,"cost_estimated":true}));
    assert_eq!(set(json!({"usd":0.5}))["ok"], true);
    assert!(r.job(&second.id).note.contains("API"));
    assert_eq!(set(json!({"usd":-1}))["ok"], false);
    assert_eq!(set(json!({}))["ok"], true);
    assert_eq!(r.job(&second.id).state, WORKING);
    assert_eq!(r.said_to(&r.job(&second.id).chat).len(), 1);
}

#[test]
fn external_work_and_routines_do_not_claim_zero_dollar_coverage() {
    let _s = serial();
    let r = Rig::new("unpriced");
    own_job(&r.project, "", "Check calendar", "account", WORKING, "").unwrap();
    assert_eq!(r.m().json()["jobs"][0]["cost"]["total"]["unknown"], 1);
    cost::routine(&r.chat, "run-1", "Hourly");
    cost::record("run-1", &json!({"cost":0.1}));
    assert_eq!(r.m().json()["requests"][1]["total"]["reported"], 0.1);
}

#[test]
fn a_real_usage_event_survives_the_log_and_a_second_turn_is_not_billed_to_a_released_chat() {
    let _s = serial();
    let r = Rig::new("usage-cost");
    chat_started(&r.chat, true);
    let j = r.start("Verify", &[]);
    let used = crate::usage::Turn {
        input: 9,
        cost: Some(0.125),
        ..Default::default()
    };
    let record = || {
        crate::usage::record_tagged(
            "claude",
            (1, None),
            &j.chat,
            Some(&r.project),
            &used,
            None,
            Some("critic"),
        )
    };
    record();
    assert_eq!(r.m().json()["requests"][0]["total"]["turns"], 1);
    assert!(drop_job(&r.project, &j.id));
    record();
    assert_eq!(r.m().json()["requests"][0]["total"]["turns"], 1);
}

#[test]
fn elapsed_limit_is_scoped_to_one_request_and_retries_obey_it() {
    let _s = serial();
    let r = Rig::new("elapsed");
    chat_started(&r.chat, true);
    let j = r.start("Build", &[]);
    chat_ended(&j.chat, &Outcome::Failed, "failed");
    change(&r.project, |m| m.costs.requests[0].at -= 120.);
    cost::set(&r.project, &json!({"minutes":1})).unwrap();
    assert!(
        message_job(&r.project, &j.id, "Retry")
            .unwrap_err()
            .contains("elapsed")
    );
    assert_eq!(r.start("Blocked", &[]).state, WAITING);
    chat_started(&r.chat, true);
    assert_eq!(r.start("New task", &[]).state, WORKING);
}
