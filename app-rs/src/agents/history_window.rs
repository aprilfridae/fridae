//! Presentation only. Cursors and rewind indices refer to the original log.
use serde_json::{Value, json};

pub(super) const PAGE: usize = 256;
/// How much of one finished thought a snapshot carries, in characters. The log keeps all of it.
const THOUGHT_MOST: usize = 4000;

/// What a finished turn's work log still shows: its thoughts, each step with what it was about, and which steps failed.
/// What a step printed and the token counts are only used while the turn runs, so they are left out.
fn finished(e: &Value) -> Option<Value> {
    match e["kind"].as_str() {
        Some("thinking_meta") => None,
        Some("tool_out") => (e["error"] == true)
            .then(|| json!({"kind":"tool_out","call":e["call"],"error":true})),
        Some("thinking") => {
            let text = e["text"].as_str()?;
            let kept = crate::store_util::clamp_chars(text, THOUGHT_MOST);
            if kept.len() == text.len() {
                return Some(e.clone());
            }
            Some(json!({"kind":"thinking","text":format!("{}…", kept.trim_end())}))
        }
        Some("tool") => {
            let mut out = json!({"kind":"tool","label":e["label"],"app":e["app"]});
            for key in ["detail", "call"] {
                if e[key].is_string() {
                    out[key] = e[key].clone();
                }
            }
            Some(out)
        }
        _ => Some(e.clone()),
    }
}

fn failed_pair(pair: &[Value]) -> Option<&Value> {
    let [start, end] = pair else { return None };
    (start["kind"] == "apptool"
        && end["kind"] == "apptool"
        && start["status"] == "running"
        && end["status"] == "failed"
        && start["call"].is_string()
        && start["call"] == end["call"]
        && start["tool"] == end["tool"]
        && end["label"].is_string()
        && [start, end]
            .iter()
            .all(|e| e["links"].as_array().is_none_or(Vec::is_empty)))
    .then_some(end)
}

/// Collapse only complete, consecutive pairs. A running call or a linked result
/// must remain available to updates from the live stream.
pub(super) fn compact(log: &[Value]) -> Vec<Value> {
    let mut out = Vec::with_capacity(log.len().min(PAGE));
    let settled = log.iter().rposition(|e| e["kind"] == "done").unwrap_or(0);
    let mut i = 0;
    while i < log.len() {
        if let Some(first) = log.get(i..i + 2).and_then(failed_pair) {
            let mut end = i + 2;
            while let Some(next) = log.get(end..end + 2).and_then(failed_pair) {
                if next["label"] != first["label"]
                    || next["tool"] != first["tool"]
                    || next["summary"] != first["summary"]
                {
                    break;
                }
                end += 2;
            }
            if end > i + 2 {
                let mut e = first.clone();
                e["repeat"] = json!((end - i) / 2);
                out.push(e);
                i = end;
                continue;
            }
        }
        if i < settled {
            out.extend(finished(&log[i]));
        } else {
            out.push(log[i].clone());
        }
        i += 1;
    }
    out
}

pub(super) fn boundary(e: &Value) -> bool {
    e["kind"] == "user" && e["steered"] != true && e["auto"] != true
}

pub(super) fn window(log: &[Value]) -> Vec<Value> {
    let edge = log.len().saturating_sub(PAGE);
    if edge == 0 {
        return compact(log);
    }
    // Use real turn boundaries, not fragments of a streaming reply. For a very
    // large turn prefer one whole turn over splitting paired tool events.
    let start = log[edge..]
        .iter()
        .position(boundary)
        .map(|i| edge + i)
        .or_else(|| log[..edge].iter().rposition(boundary))
        .unwrap_or(0);
    if start == 0 {
        return compact(log);
    }
    let earlier = &log[..start];
    let users = earlier.iter().filter(|e| e["kind"] == "user").count();
    let mut out = vec![json!({"kind":"history_before","before":start,"users":users})];
    // Carry state across the boundary without cloning old transcript bodies.
    let mut state = Vec::new();
    for kind in ["ai", "model", "account", "account_pick", "context"] {
        if let Some(i) = earlier.iter().rposition(|e| e["kind"] == kind) {
            state.push(i);
        }
    }
    state.sort_unstable();
    for i in state {
        let mut e = earlier[i].clone();
        if e["kind"] == "account" {
            e["picked"] = json!(false);
        }
        if e["kind"] == "model" {
            e["reported"] = json!(false);
        }
        out.push(e);
    }
    out.extend(compact(&log[start..]));
    out
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_turns_have_absolute_user_offsets_and_older_pages_are_lossless() {
        let log: Vec<Value> = (0..1200)
            .flat_map(|i| {
                [
                    json!({"kind":"user","text":i.to_string()}),
                    json!({"kind":"text","text":"reply"}),
                    json!({"kind":"done"}),
                ]
            })
            .collect();
        let mut end = log.len();
        let mut found = Vec::new();
        while end > 0 {
            let page = window(&log[..end]);
            assert!(page.len() <= 260, "large replay: {}", page.len());
            let start = page[0]["before"].as_u64().unwrap_or(0) as usize;
            assert!(start < end);
            if start > 0 {
                assert_eq!(page[0]["users"], start / 3);
            }
            let mut body = page
                .into_iter()
                .filter(|e| e["kind"] != "history_before")
                .collect::<Vec<_>>();
            assert_eq!(body[0]["kind"], "user");
            body.append(&mut found);
            found = body;
            end = start;
        }
        assert_eq!(found, log);
    }

    #[test]
    fn identical_failures_take_one_slot_without_damaging_the_original() {
        let mut log = vec![json!({"kind":"user","text":"hello"})];
        for i in 0..7005 {
            for status in ["running", "failed"] {
                log.push(
                    json!({"kind":"apptool","call":i.to_string(),"status":status,
                    "tool":"worktree_swarm","label":"Same","links":[]}),
                );
            }
        }
        log.push(json!({"kind":"text","text":"keep"}));
        let page = window(&log);
        assert_eq!(page.len(), 3);
        assert_eq!(page[1]["repeat"], 7005);
        assert_eq!(page[1]["status"], "failed");
        assert_eq!(page[2]["text"], "keep");
        assert_eq!(log.len(), 14012);
        assert!(log[2].get("repeat").is_none());
    }

    #[test]
    fn recent_snapshot_hides_finished_tool_output_but_keeps_active_output_and_different_failures() {
        let log = vec![
            json!({"kind":"user","text":"first"}),
            json!({"kind":"tool","call":"x"}),
            json!({"kind":"tool_out","call":"x","tail":"old"}),
            json!({"kind":"done"}),
            json!({"kind":"user","text":"next"}),
            json!({"kind":"tool","call":"y"}),
            json!({"kind":"tool_out","call":"y","tail":"active"}),
            json!({"kind":"apptool","call":"1","tool":"a","status":"running"}),
            json!({"kind":"apptool","call":"1","tool":"a","status":"failed","label":"Failed","summary":{"verb":"ran"}}),
            json!({"kind":"apptool","call":"2","tool":"a","status":"running"}),
            json!({"kind":"apptool","call":"2","tool":"a","status":"failed","label":"Failed","summary":{"verb":"started"}}),
        ];
        let recent = window(&log);
        assert!(!recent.iter().any(|e| e["tail"] == "old"));
        assert!(recent.iter().any(|e| e["tail"] == "active"));
        assert_eq!(recent.iter().filter(|e| e["status"] == "failed").count(), 2);
        assert_eq!(log[2]["tail"], "old");
    }

    #[test]
    fn a_finished_turn_keeps_its_thoughts_and_steps_but_not_what_the_steps_printed() {
        let long = "é".repeat(THOUGHT_MOST + 50);
        let log = vec![
            json!({"kind":"user","text":"go"}),
            json!({"kind":"thinking","text":"Look at the door first."}),
            json!({"kind":"thinking_meta","tokens":40}),
            json!({"kind":"tool","label":"Ran a command","detail":"cargo test","call":"a","input":"big"}),
            json!({"kind":"tool_out","call":"a","tail":"3 failed","error":true}),
            json!({"kind":"tool","label":"Read a file","detail":"door.rs","call":"b"}),
            json!({"kind":"tool_out","call":"b","tail":"fn door()","error":false}),
            json!({"kind":"thinking","text":long.clone()}),
            json!({"kind":"done","took":12.5}),
        ];
        let shown = window(&log);
        assert_eq!(
            shown[..5],
            [
                json!({"kind":"user","text":"go"}),
                json!({"kind":"thinking","text":"Look at the door first."}),
                json!({"kind":"tool","label":"Ran a command","app":null,"detail":"cargo test","call":"a"}),
                json!({"kind":"tool_out","call":"a","error":true}),
                json!({"kind":"tool","label":"Read a file","app":null,"detail":"door.rs","call":"b"}),
            ]
        );
        let thought = shown[5]["text"].as_str().unwrap();
        assert_eq!(thought.chars().count(), THOUGHT_MOST + 1);
        assert!(thought.ends_with('…'));
        assert_eq!(shown[6]["took"], 12.5);
        assert_eq!(shown.len(), 7);
        assert_eq!(log[7]["text"], json!(long));
    }

    #[test]
    fn a_turn_says_how_long_it_ran_and_a_page_that_loads_inside_it_how_long_it_has_run() {
        let a = super::super::Agent::new("c-clock".into(), "Clock");
        a.lock().phase = super::super::TurnPhase::Running;
        a.put("busy", json!({"value": true}));
        a.lock().busy_since -= 90.0;
        a.put("busy", json!({"value": true}));
        let events = a.page_snapshot(true)["events"].as_array().unwrap().clone();
        let busy = events.iter().find(|e| e["kind"] == "busy").unwrap();
        assert!((90.0..95.0).contains(&busy["elapsed"].as_f64().unwrap()));
        a.put_done();
        a.put_done();
        let st = a.lock();
        let took: Vec<&Value> = st.log.iter().filter(|e| e["kind"] == "done").map(|e| &e["took"]).collect();
        assert!((90.0..95.0).contains(&took[0].as_f64().unwrap()));
        assert!(took[1].is_null());
    }

    #[test]
    fn paged_snapshot_preserves_live_order_and_validates_older_requests() {
        let a = super::super::Agent::new("c-paging".into(), "Page");
        {
            let mut st = a.lock();
            st.ai = Some("claude".into());
            for n in 0..350 {
                st.log.push(json!({"kind":"user","text":n.to_string()}));
                st.log.push(json!({"kind":"done"}));
            }
        }
        let snap = a.page_snapshot(true);
        let events = snap["events"].as_array().unwrap();
        let cursor = events
            .iter()
            .find(|e| e["kind"] == "history_before")
            .unwrap();
        let end = cursor["before"].as_u64().unwrap() as usize;
        let users = cursor["users"].as_u64().unwrap() as usize;
        assert_eq!(users * 2, end);
        assert_eq!(a.history_before(end, users)["ok"], true);
        assert_eq!(a.history_before(end, users + 1)["ok"], false);
        assert_eq!(a.history_before(usize::MAX, users)["ok"], false);
        assert_eq!(a.snapshot()["events"].as_array().unwrap().len(), 701);
        a.lock().log.clear();
        assert_eq!(a.history_before(end, users)["ok"], false);
    }
}
