//! Project only display data from the unofficial Grok transcript. Never pass
//! through file paths, request IDs, option values, drafts or action payloads.
//! The plain copy is also what older clients and text-only history see.
use serde_json::{Value, json};

fn field<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key)?.as_str().map(str::trim).filter(|s| !s.is_empty())
}

fn step(v: &Value) -> Option<Value> {
    let prompt = field(v, "prompt")?;
    let options = v["options"].as_array()?;
    if prompt.len() > 4096 || !(1..=40).contains(&options.len()) { return None; }
    let labels = options.iter().map(|o| field(o, "label").filter(|s| s.len() <= 1024)).collect::<Option<Vec<_>>>()?;
    Some(json!({"prompt": prompt, "options": labels, "multi": v["multiSelect"] == true, "custom": v["allowCustom"] == true}))
}

fn questions(w: &Value) -> Option<Vec<Value>> {
    let steps = match w.get("steps") {
        Some(Value::Array(a)) if (1..=12).contains(&a.len()) => a.iter().map(step).collect::<Option<Vec<_>>>()?,
        None => vec![step(w)?],
        _ => return None,
    };
    (serde_json::to_vec(&steps).ok()?.len() <= 32_768).then_some(steps)
}

pub(super) fn project(agent: &str, d: &Value) -> Value {
    let m = &d["message"];
    let w = &m["widget"];
    let kind = field(m, "type").unwrap_or("message");
    let mut card = json!({"agent":agent});
    let mut lines = Vec::new();
    if kind == "widget" && let Some(steps) = questions(w) {
        if steps.len() > 1 && let Some(title) = field(w, "prompt") {
            let title: String = title.chars().take(1024).collect();
            lines.push(title.clone());
            card["title"] = json!(title);
        }
        for s in &steps {
            lines.push(s["prompt"].as_str().unwrap_or_default().to_string());
            lines.extend(s["options"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|l| format!("• {l}")));
        }
        card["steps"] = Value::Array(steps);
        if d["widgetSkipped"] == true { card["state"] = json!("Skipped"); }
        else if !d["respondedValue"].is_null() { card["state"] = json!("Answered"); }
        if let Some(state) = card["state"].as_str() { lines.push(state.to_string()); }
    } else {
        // Unknown card types stay readable even if this client has never seen them.
        let label = kind.replace(['-', '_'], " ");
        lines.push(format!("Grok Bot · {}", label.chars().take(64).collect::<String>()));
        for item in [m, w] {
            for key in ["file_name", "title", "name", "prompt", "content", "description", "alt"] {
                if let Some(s) = field(item, key) {
                    let s: String = s.chars().take(1024).collect();
                    if !lines.contains(&s) { lines.push(s); }
                }
            }
        }
    }
    json!({"text":lines.join("\n"), "grok":card, "pics":{}})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_only_history_and_malformed_cards() {
        let v = project("demo", &json!({"respondedValue":"private","message":{"type":"widget","widget":{
            "prompt":"Plan","steps":[{"prompt":"When","options":[{"label":"Now"}]},
            {"prompt":"Where","multiSelect":true,"options":[{"label":"Here"},{"label":"There"}]}]}}}));
        assert_eq!(v["grok"]["state"], "Answered");
        assert_eq!(v["grok"]["steps"][1]["multi"], true);
        assert!(!v.to_string().contains("private"));
        let skipped = project("demo", &json!({"widgetSkipped":true,"message":{"type":"widget","widget":{
            "prompt":"Pick","options":[{"label":"A"}]}}}));
        assert_eq!(skipped["grok"]["state"], "Skipped");
        let bad = project("demo", &json!({"message":{"type":"widget","widget":{"prompt":"Choose","options":[{"id":"secret"}]}}}));
        assert!(bad["grok"]["steps"].is_null() && bad["text"].as_str().unwrap().contains("Choose"));
        assert!(!bad.to_string().contains("secret"));
    }
}
