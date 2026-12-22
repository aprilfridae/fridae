//! Looks questions up in the knowledge base (one `rbx lookup` for all of them), and tells whether a quote really
//! stands in the text it is said to come from.

use crate::paths::{self, Start};
use regex::Regex;
use serde_json::{Value, json};
use std::{collections::HashSet, io::{Read, Write}, process::Stdio, sync::{LazyLock, mpsc}, thread, time::Duration};

pub const PER_PART: usize = 3;
const SEARCH_LIMIT: Duration = Duration::from_secs(15);
const QUOTE_MATCH: f64 = 0.9;
const QUOTE_MIN_WORDS: usize = 3;

const NEGATIONS: &[&str] = &[
    "not", "no", "never", "cannot", "none", "nobody", "nothing", "nowhere", "nor", "neither", "without", "dont", "doesnt",
    "didnt", "isnt", "arent", "wasnt", "werent", "cant", "wont", "shouldnt", "mustnt", "wouldnt", "couldnt", "hasnt",
    "havent", "hadnt", "neednt", "aint", "shant",
];

/// One knowledge passage hit for a question part.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit { pub shelf: String, pub title: String, pub heading: String, pub text: String }

/// A split question part paired with its retrieved hits.
#[derive(Clone, Debug, PartialEq)]
pub struct Part { pub question: String, pub hits: Vec<Hit> }

// ------------------------------------------------------------------ claims, their quotes, and the support check

fn words(text: &str) -> Vec<String> {
    text.chars().filter(|c| !matches!(c, '\'' | '\u{2019}'))
        .map(|c| if c.is_alphanumeric() { c.to_lowercase().next().unwrap_or(c) } else { ' ' })
        .collect::<String>().split_whitespace().map(str::to_string).collect()
}

fn is_fact_word(w: &str) -> bool { w.chars().any(char::is_numeric) || NEGATIONS.contains(&w) }

/// Whether `quote` appears in `passage` (exact after normalization, or >=90% words in one window preserving numbers/negations).
pub fn quote_found(quote: &str, passage: &str) -> bool {
    let (q, p) = (words(quote), words(passage));
    if q.len() < QUOTE_MIN_WORDS || p.is_empty() { return false; }
    if format!(" {} ", p.join(" ")).contains(&format!(" {} ", q.join(" "))) { return true; }
    let (need, span) = ((q.len() as f64 * QUOTE_MATCH).ceil() as usize, (q.len() + 2).min(p.len()));
    (0..=p.len() - span).any(|at| {
        let (window, mut used, mut found) = (&p[at..at + span], vec![false; span], 0);
        for w in &q {
            match (0..span).find(|&i| !used[i] && &window[i] == w) {
                Some(i) => { used[i] = true; found += 1; }
                None if is_fact_word(w) => return false,
                None => {}
            }
        }
        let (Some(first), Some(last)) = (used.iter().position(|&u| u), used.iter().rposition(|&u| u)) else { return false };
        found >= need && !(first..=last).any(|i| !used[i] && is_fact_word(&window[i]))
    })
}

/// Parse `rbx lookup` JSON output into ordered `Part` results.
pub fn parse_lookup(asked: &[String], out: &str) -> Result<Vec<Part>, String> {
    let v: Value = serde_json::from_str(out.trim()).map_err(|e| format!("the lookup's answer did not read: {e}"))?;
    let got = v["parts"].as_array().ok_or("the lookup gave no parts")?;
    if !got.is_empty() && got.iter().all(|p| p["error"].is_string()) {
        return Err(format!("every part failed: {}", got[0]["error"].as_str().unwrap_or("")));
    }
    let s = |h: &Value, k: &str| h[k].as_str().unwrap_or("").trim().to_string();
    Ok(asked.iter().enumerate().map(|(i, q)| Part {
        question: q.clone(),
        hits: got.get(i).and_then(|p| p["hits"].as_array()).into_iter().flatten().take(PER_PART)
            .map(|h| Hit { shelf: s(h, "shelf"), title: s(h, "title"), heading: s(h, "heading"), text: s(h, "text") })
            .filter(|h| !h.title.is_empty() && !h.text.is_empty()).collect(),
    }).collect())
}

/// Run `rbx lookup` for all question parts in a single subprocess call.
#[cfg_attr(test, allow(dead_code))]
pub fn search_cli(project: &str, asked: &[String]) -> Result<Vec<Part>, String> {
    let mut cmd = paths::cli(&["lookup"]);
    cmd.env("RBXKIT_PROJECT", project).env("FRIDAE_RAG_FILE", crate::rag::endpoint_file())
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = cmd.start().map_err(|e| format!("could not start the search: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(json!({"queries": asked, "k": PER_PART}).to_string().as_bytes());
    }
    let mut stdout = child.stdout.take().ok_or("no output")?;
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || { let mut s = String::new(); let _ = stdout.read_to_string(&mut s); let _ = tx.send(s); });
    match rx.recv_timeout(SEARCH_LIMIT) {
        Ok(out) => {
            if !child.wait().map(|s| s.success()).unwrap_or(false) && out.trim().is_empty() {
                return Err("the search ended with an error".into());
            }
            parse_lookup(asked, &out)
        }
        Err(_) => { let _ = child.kill(); let _ = child.wait(); Err("the search took too long".into()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lookups_answer_reads_into_parts() {
        let asked = vec!["a".to_string(), "b".to_string()];
        let out = r#"{"parts": [{"query": "a", "via": "rag", "hits": [{"shelf": "guides", "title": "Roblox UI", "heading": "Safe area", "text": "Use the safe area."}, {"shelf": "vault", "title": "", "text": "dropped"}]}, {"query": "b", "via": "", "hits": [], "error": "OSError"}]}"#;
        let parts = parse_lookup(&asked, out).unwrap();
        assert_eq!(parts[0].hits, vec![Hit { shelf: "guides".into(), title: "Roblox UI".into(), heading: "Safe area".into(), text: "Use the safe area.".into() }]);
        assert!(parts[1].hits.is_empty());
        assert!(parse_lookup(&asked, "Traceback").is_err());
        assert!(parse_lookup(&asked, r#"{"parts": [{"error": "x"}, {"error": "y"}]}"#).is_err());
    }

    const DRAGS: &str = "Disable ProximityPrompts on the client while a touch drag is held, then enable them again when the drag ends. LuckyBottle stole the first touch.";
    const SAFE: &str = "On a phone of 844x369 keep the ThrowMeter and the skip counter inside the GUI inset, 24 px from each edge.";

    #[test]
    fn a_quote_must_stand_in_its_passage_and_a_faithful_paraphrase_does() {
        // case, spaces and punctuation aside
        assert!(quote_found("disable proximityprompts on the client -- while a TOUCH drag is held", DRAGS));
        // one word changed and one left out in nineteen: kept
        assert!(quote_found("Disable the ProximityPrompts on the client while a touch drag is held, then enable them when the drag ends", DRAGS));
        // made up, or the passage's words in another passage's sense: dropped
        assert!(!quote_found("ProximityPrompts never interfere with touch drags on any device", DRAGS));
        assert!(!quote_found("keep the ThrowMeter 48 px from the top of the screen at all times", SAFE));
        // too short to support anything
        assert!(!quote_found("the drag", DRAGS));
    }

    #[test]
    fn the_one_word_a_quote_may_change_is_never_a_number_or_a_negation() {
        const VFX: &str = "Ambient emitters: at most 20 particles a second each, 4 emitters per area.";
        assert!(quote_found("Ambient emitters: at most 20 particles a second each, 4 emitters per area", VFX));
        // the fact itself changed: 20 -> 200
        assert!(!quote_found("Ambient emitters: at most 200 particles a second each, 4 emitters per area", VFX));
        // a number dropped from the middle of the stretch
        assert!(!quote_found("Ambient emitters: at most particles a second each, 4 emitters per area", VFX));
        // an ordinary word may still differ
        assert!(quote_found("Ambient emitters: at most 20 particles a second each, 4 emitters per zone", VFX));
        const TRADE: &str = "Players can not trade pets with friends in the hub or the market square.";
        // "not" dropped, "not" added, a negation changed
        assert!(!quote_found("Players can trade pets with friends in the hub or the market square", TRADE));
        assert!(!quote_found("Players can trade pets with friends in the hub or the market square", &TRADE.replace("can not", "can't")));
        assert!(!quote_found("Players can not trade pets with friends in the hub or the market square", &TRADE.replace("can not", "can")));
        assert!(!quote_found("Players can never trade pets with friends in the hub or the market square", TRADE));
        assert!(quote_found("Players can’t trade pets with friends in the hub or the market place", &TRADE.replace("can not", "can't")));
    }

}
