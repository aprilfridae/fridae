//! The AIs and models experts and helpers run on: their names, the user's Setup > Experts table, and what a chat is told
//! when a turn ran on another model than the one set.

use crate::prelude::*;
use crate::{antigravity, codex, cursor, opencode};

/// Settings key for "The Lead may pick an AI for a job".
pub const LEAD_PICKS: &str = "lead_picks_ai";
pub fn lead_may_pick(cfg: &Object) -> bool { cfg.get(LEAD_PICKS).and_then(Value::as_bool).unwrap_or(true) }

/// Check that a CLI model id is safe (alphanumeric start, <=120 chars, safe charset).
pub fn model_id_ok(id: &str) -> bool {
    id.len() <= 120
        && id.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && id.is_plain("._:[]=,-/")
}

/// Said when a turn runs on another model than the one asked for.
#[derive(Debug, PartialEq)]
pub struct Swap { pub chat: String, pub free: bool }

/// None when `asked` is what `runs`, or no model id.
pub fn swap_line(ai: &str, asked: Option<&str>, runs: Option<&str>, why: Option<opencode::Caveat>) -> Option<Swap> {
    let asked = asked.filter(|a| !a.is_empty() && model_id_ok(a) && Some(*a) != runs)?;
    let shown = runs.map_or_else(|| format!("{}'s own choice", agents::ai_label(ai)), |m| model_name(ai, m));
    let because = why.map(|c| format!(" {}", c.after_swap())).unwrap_or_default();
    Some(Swap {
        chat: format!("{} is not available, so this ran on {shown}.{because}", model_name(ai, asked)),
        free: why.is_some_and(opencode::Caveat::says_free),
    })
}

fn model_pairs(ai: &str) -> Vec<(String, String)> {
    match ai {
        "claude" => agents::MODELS.iter().map(|m| ((*m).to_string(), model_name("claude", m))).chain(crate::claude_live::models()).collect(),
        "gemini" => antigravity::models().to_vec(),
        "chatgpt" => codex::models(),
        "cursor" => cursor::models(),
        "opencode" => opencode::models(),
        _ => Vec::new(),
    }
}

pub fn models_of(ai: &str) -> Vec<String> { model_pairs(ai).into_iter().map(|(id, _)| id).collect() }

pub fn default_of(ai: &str) -> Option<String> {
    match ai {
        "claude" => Some("opus".to_string()),
        "gemini" => antigravity::default_model(),
        "chatgpt" => codex::default_model(),
        "cursor" => cursor::default_model(),
        "opencode" => opencode::default_model(),
        _ => None,
    }
}

/// Display name of a model id ("opus" -> "Opus", etc.).
pub fn model_name(ai: &str, id: &str) -> String {
    let models = match ai {
        "claude" => crate::claude_live::models(),
        "gemini" => antigravity::models(),
        "chatgpt" => codex::models(),
        "cursor" => cursor::models(),
        "opencode" => return opencode::model_name(id),
        _ => Vec::new(),
    };
    models.into_iter().find(|(m, _)| m == id).map(|(_, n)| n).unwrap_or_else(|| {
        let mut c = id.chars();
        c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
    })
}

/// `"AI · Model"` badge when an expert differs from its Lead's AI/model.
pub fn runs_on(ai: &str, model: Option<&str>, lead_ai: &str, lead_model: Option<&str>) -> Option<String> {
    let mine = model.owned().or_else(|| default_of(ai));
    let lead = lead_model.owned().or_else(|| default_of(lead_ai));
    if ai == lead_ai && mine == lead { return None; }
    Some(mine.map_or_else(|| agents::ai_label(ai).to_string(), |m| format!("{} · {}", agents::ai_label(ai), model_name(ai, &m))))
}

/// Save or clear one Setup > Experts row.
pub fn set_entry(expert: &str, ai: &str, model: &str) -> Result<Value> {
    let expert = expert.trim();
    if expert.is_empty() || expert.len() > 40 || !expert.is_plain("-_") {
        bail!("Not an expert id.");
    }
    let ai = ai.trim().to_ascii_lowercase();
    if !(ai.is_empty() || ai == "lead") && !crate::caps::expert_ais().contains(&ai.as_str()) {
        bail!("{} cannot run experts here.", agents::ai_label(&ai));
    }
    let model = model.trim();
    if !model.is_empty() && !model_id_ok(model) { bail!("Not a model id."); }
    Ok(paths::update_config(|cfg| {
        let mut table = cfg.get("expert_ai").and_then(Value::as_object).cloned().unwrap_or_default();
        if ai.is_empty() || ai == "lead" {
            table.remove(expert);
        } else {
            let mut row = json!({"ai": ai});
            if !model.is_empty() { row["model"] = json!(model); }
            table.insert(expert.to_string(), row);
        }
        cfg.set("expert_ai", Value::Object(table.clone()));
        Value::Object(table)
    }))
}

/// `GET /api/experts` payload: roster experts, user table, AI capabilities, and Cursor gaps.
pub fn listing() -> Value {
    let roster: Value = read_json(paths::kit_team(&paths::PATHS.kit).join("roster.json")).unwrap_or(Value::Null);
    let experts: Vec<Value> = roster.as_array().into_iter().flatten()
        .filter(|e| e["kind"] != "lead" && e["id"].is_string())
        .map(|e| json!({"id": e["id"], "name": e.str("name").or(e.str("id")), "job": e["job"]}))
        .collect();
    let cfg = paths::guarded_settings();
    let ais: Vec<Value> = crate::caps::expert_ais().into_iter().map(|ai| {
        let models: Vec<Value> = model_pairs(ai).into_iter().map(|(id, n)| json!([id, n])).collect();
        json!({"id": ai, "name": agents::ai_label(ai), "installed": paths::find_ai(ai).is_some(), "models": models, "default": default_of(ai)})
    }).collect();
    json!({"experts": experts, "table": cfg.get("expert_ai").cloned().unwrap_or(json!({})), "ais": ais, "gaps": {"cursor": cursor::EXPERT_GAP}, "lead_may_pick": lead_may_pick(&cfg)})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_that_runs_on_another_model_than_asked_says_so() {
        // what was asked for runs, or nothing was asked for: nothing to say
        assert_eq!(swap_line("cursor", Some("auto"), Some("auto"), None), None);
        assert_eq!(swap_line("cursor", None, Some("auto"), None), None);
        assert_eq!(swap_line("claude", Some("--yolo"), Some("opus"), None), None, "not a model id: never shown");
        let s = swap_line("claude", Some("newest"), Some("opus"), None).unwrap();
        assert_eq!((s.chat.as_str(), s.free), ("Newest is not available, so this ran on Opus.", false));
        // OpenCode, not signed in: the user reads names and what to do
        let s = swap_line("opencode", Some("opencode/deepseek-v4.1-flash"), Some("opencode/deepseek-v4.1-flash-free"), Some(opencode::Caveat::NotSignedIn)).unwrap();
        assert_eq!(s.chat, "OpenCode Zen · deepseek-v4.1-flash is not available, so this ran on OpenCode Zen · deepseek-v4.1-flash-free. Sign in under Setup, Connections to use paid models.");
        assert!(s.free, "the chat has now been told it is on a free model");
        // its twin is billed per use, so the default ran: said with where the user can choose it
        let s = swap_line("opencode", Some("opencode-go/claude-opus-5-5"), Some("opencode-go/claude-haiku-5-5"), Some(opencode::Caveat::PerUseLeft)).unwrap();
        assert_eq!(s.chat, "OpenCode Go · claude-opus-5-5 is not available, so this ran on OpenCode Go · claude-haiku-5-5. The same model billed per use is yours to pick in the model picker.");
        assert!(!s.free);
        // the default that ran is the user's own pick of a model billed per use
        let s = swap_line("opencode", Some("opencode-go/gone"), Some("opencode/claude-opus-5-5"), Some(opencode::Caveat::PerUse)).unwrap();
        assert_eq!(s.chat, "OpenCode Go · gone is not available, so this ran on OpenCode Zen · claude-opus-5-5. It is billed per use, not on your plan.");
        // the tag under a message holds two short sentences at most, whatever there is to add
        for c in [opencode::Caveat::NotSignedIn, opencode::Caveat::Pending, opencode::Caveat::NoPlan, opencode::Caveat::PerUse, opencode::Caveat::PerUseLeft, opencode::Caveat::PerUseAsked] {
            let s = swap_line("opencode", Some("opencode/a"), Some("opencode/b"), Some(c)).unwrap();
            assert_eq!(s.chat.matches(". ").count(), 1, "{}", s.chat);
        }
    }

    #[test]
    fn a_model_id_from_an_agent_is_checked() {
        for ok in ["auto", "gpt-5.3-codex", "opencode-go/glm-5.3", "claude-4.5-sonnet[1m]", "gemini-3.1-pro:high"] {
            assert!(model_id_ok(ok), "{ok}");
        }
        for bad in ["--yolo", "", "a b", "x;rm", "-m", &"a".repeat(121)] {
            assert!(!model_id_ok(bad), "{bad}");
        }
    }

    #[test]
    fn the_line_names_the_ai_only_when_it_differs_from_the_leads() {
        assert_eq!(runs_on("claude", Some("opus"), "claude", None), None, "opus is Claude's default");
        assert_eq!(runs_on("claude", Some("haiku"), "claude", Some("opus")).as_deref(), Some("Claude · Haiku"));
        assert!(runs_on("cursor", Some("gpt-5.3-codex"), "claude", Some("opus")).unwrap().starts_with("Cursor · "));
    }

    #[test]
    fn the_table_takes_only_ids_an_ai_could_take() {
        assert!(set_entry("../x", "cursor", "").is_err());
        assert!(set_entry("world", "cursor", "--yolo").is_err());
        assert!(lead_may_pick(&serde_json::Map::new()), "on unless switched off");
    }
}
