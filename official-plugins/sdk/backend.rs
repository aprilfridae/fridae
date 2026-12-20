//! API 1. A handler edits one draft. The host commits it only on success.
//! Keep handlers short and deterministic. Background work runs outside this lock.
pub use serde_json::{Value, json};
pub type Reply = Result<Value, String>;

pub enum Event<'a> {
    Installed,
    Enabled,
    Disabled,
    Removed,
    Command { name: &'a str, input: &'a Value },
}

pub struct Context<'a> {
    id: &'a str,
    state: &'a mut Value,
}

impl<'a> Context<'a> {
    pub(crate) fn new(id: &'a str, state: &'a mut Value) -> Self {
        Self { id, state }
    }
    pub fn id(&self) -> &str {
        self.id
    }

    /// Private to this plugin's storage namespace. Never store secrets here.
    pub fn get(&self, key: &str) -> &Value {
        &self.state["data"][self.id][key]
    }

    pub fn put(&mut self, key: &str, value: Value) -> Result<(), String> {
        if key.is_empty()
            || key.len() > 64
            || !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err("Invalid plugin storage key.".into());
        }
        let mut next = self.state["data"][self.id].clone();
        next[key] = value;
        if next.to_string().len() > 65536 {
            return Err("Plugin storage exceeds 64 KiB.".into());
        }
        self.state["data"][self.id] = next;
        Ok(())
    }

    pub fn has(&self, capability: &str) -> bool {
        self.declares("capabilities", capability)
    }

    fn declares(&self, field: &str, key: &str) -> bool {
        self.state["catalog"]["packages"][self.id][field]
            .as_array()
            .is_some_and(|keys| keys.iter().any(|k| k == key))
    }

    pub fn configure(&mut self, input: &Value) -> Reply {
        let key = input["key"].as_str().ok_or("Missing preference key.")?;
        let on = input["value"].as_bool().ok_or("Expected true or false.")?;
        if !self.declares("settings", key) {
            return Err(format!("Undeclared preference {key}."));
        }
        // Keep the pre-SDK keys used by existing profiles and Python workers.
        match (self.id, key) {
            ("vault", "guides" | "skills") | ("roblox", "studioPlay" | "studioLogs") => {
                self.state["options"][key] = json!(on)
            }
            _ => self.state["preferences"][self.id][key] = json!(on),
        }
        Ok(json!(on))
    }

    pub fn preference(&self, key: &str) -> bool {
        if !self.declares("settings", key) {
            return false;
        }
        match (self.id, key) {
            ("vault", "guides" | "skills") | ("roblox", "studioPlay" | "studioLogs") => {
                self.state["options"][key] == true
            }
            _ => self.state["preferences"][self.id][key] == true,
        }
    }

    pub fn pause_publishing(&mut self, paused: bool) -> Reply {
        if self.id != "shorts" || !self.has("publish") {
            return Err("Publishing unavailable.".into());
        }
        self.state["paused"] = json!(paused);
        Ok(Value::Null)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn storage_and_preferences_are_scoped_even_with_identical_keys() {
        let mut state = json!({"catalog":{"packages":{"one":{"settings":["compact"]},"two":{"settings":["compact"]}}}});
        let mut a = Context::new("one", &mut state);
        a.put("count", json!(42)).unwrap();
        a.configure(&json!({"key":"compact","value":true})).unwrap();
        assert!(a.preference("compact"));
        assert!(a.put("count", json!("x".repeat(65536))).is_err());
        assert_eq!(a.get("count"), 42);
        let mut b = Context::new("two", &mut state);
        assert!(b.get("count").is_null() && !b.preference("compact"));
        assert!(b.pause_publishing(false).is_err());
        assert!(b.put("../one", json!(0)).is_err());
    }
}
