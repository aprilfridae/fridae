//! Small tool-free models for chat titles and explicit task verification.
use crate::prelude::*;
use crate::agents::Writer;

pub const OPENCODE_FLASH: &str = "opencode-go/deepseek-v4.1-flash";
fn level_rank(id: &str) -> usize {
    match id.rsplit('-').next().unwrap_or("") {
        "minimal" => 0, "low" => 1, "medium" => 2, "high" => 3, "xhigh" => 4, "max" => 5, _ => 6,
    }
}

pub fn default_model(ai: &str, list: &[String]) -> Option<String> {
    match ai {
        "claude" => Some("sonnet".into()),
        "gemini" => list.iter().filter(|m| m.to_lowercase().contains("hydrogen")).min_by_key(|m| level_rank(m)).cloned(),
        "opencode" if list.is_empty() || list.iter().any(|m| m == OPENCODE_FLASH) => Some(OPENCODE_FLASH.into()),
        "opencode" => list.iter().find(|m| m.starts_with("opencode-go/") && m.contains("flash")).or_else(|| list.iter().find(|m| m.contains("flash"))).cloned(),
        "cursor" if list.is_empty() || list.iter().any(|m| m == "auto") => Some("auto".into()),
        "cursor" => list.iter().find(|m| ["mini", "flash", "fast"].iter().any(|w| m.contains(w))).cloned(),
        _ => None,
    }
}

pub fn critic_writer(base: &Writer) -> Option<Writer> {
    let model_of = |ai: &str| default_model(ai, &crate::expert_ai::models_of(ai));
    let default_ai = paths::default_ai();
    let chat_writer = base;
    if chat_writer.runs_without_tools() && !chat_writer.ai.is_empty() {
        return Some(Writer { model: model_of(&chat_writer.ai).or_else(|| chat_writer.model.clone()), session: None, ..chat_writer.clone() });
    }
    let other = Writer { ai: default_ai.clone(), account: 1, ..Writer::default() };
    (!default_ai.is_empty() && other.runs_without_tools()).then(|| Writer { model: model_of(&default_ai), ..other })
}

#[cfg(not(test))]
pub fn verify(writer: &Writer, prompt: &str, limit: Duration) -> Result<(String, crate::usage::Turn)> {
    agents::own_writes_within(writer, None, prompt, &AtomicBool::new(false), limit).map_err(|f| f.why)
}
#[cfg(test)]
pub fn verify(_: &Writer, _: &str, _: Duration) -> Result<(String, crate::usage::Turn)> {
    Err("No live model in tests".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn verification_has_no_live_chat_session() {
        let writer = Writer { ai: "claude".into(), session: Some("existing".into()), ..Writer::default() };
        let critic = critic_writer(&writer).unwrap();
        assert_eq!(critic.ai, "claude");
        assert!(critic.session.is_none());
        assert_eq!(default_model("opencode", &[]).as_deref(), Some(OPENCODE_FLASH));
    }
}
