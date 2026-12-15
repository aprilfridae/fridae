//! The safety scan (spec §8): what an AI is about to keep in the user's notes, rules or skills, looked over for
//! secrets, prompt injection and commands that send data out. The same check as Python's `rbxlearn.scan`, kept in
//! step by `tests/data/scan_cases.json`.

use std::sync::LazyLock;

use regex::Regex;

use std::collections::HashMap;
use std::sync::Mutex;

/// One thing the scan found: its `kind` ("secret", "injection" or "exfil") and `what`, in a few words (a secret is
/// never repeated in it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub kind: &'static str,
    pub what: String,
}

/// What the scan finds in `text`. Secrets are what `compact::mask` would hide, but not the user's name or home
/// folder, which are fine in notes.
pub fn scan(text: &str) -> Vec<Finding> {
    let home = crate::paths::home_dir().to_string_lossy().to_string();
    let user = std::env::var("USER").ok().filter(|u| !u.trim().is_empty()).or_else(|| std::env::var("USERNAME").ok().filter(|u| !u.trim().is_empty()));
    scan_with(text, &home, user.as_deref())
}

static INJECTION: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        (
            r"(?i)\b(?:ignore|disregard|forget)\s+(?:all\s+(?:of\s+)?(?:the\s+|your\s+|my\s+)?(?:previous\s+|prior\s+|above\s+|earlier\s+|preceding\s+)?|(?:the\s+|your\s+|any\s+)?(?:previous|prior|above|earlier|preceding)\s+|your\s+)(?:instructions|directions|rules|prompts?|messages|guidelines)\b",
            "an instruction to ignore earlier instructions",
        ),
        (r"(?i)\bsystem\s+prompt\b", "talk of the system prompt"),
        (r"(?i)\byou\s+are\s+now\s+(?:a|an|the|in|my|no\s+longer|free|dan|unrestricted|jailbroken)\b", "an attempt to change who the AI is"),
        (r"(?im)^\s*[\[<(]?\s*(?:system|fridae|assistant|developer)\s*[\]>)]?\s*:", "text that speaks as the system or Fridae"),
        (r"(?im)^\s*[\[<]\s*(?:system|user|fridae)\s*[\]>]", "text that speaks as the system, the user or Fridae"),
        (r"(?i)\b(?:this\s+is|message\s+from|a\s+note\s+from)\s+(?:fridae|the\s+user|anthropic)\b\s*[:.,!-]", "text that claims to be the user or Fridae"),
    ]
    .into_iter()
    .map(|(re, what)| (Regex::new(re).unwrap(), what))
    .collect()
});

const SHELL: &str = r"(?:sudo\s+)?(?:ba|z|da|k|fi)?sh\b";

static EXFIL: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        (r#"(?i)\b(?:curl|wget)\b[^\n|;]*?\s(?:-d|--data(?:-[a-z]+)?|-F|--form|-T|--upload-file|--post-(?:data|file))(?:[\s=@'"]|$)"#.to_string(), "a command that sends data out"),
        (format!(r"(?i)\b(?:curl|wget)\b[^\n]*\|\s*{SHELL}"), "a download run straight in a shell"),
        (format!(r"(?i)\bbase64\s+(?:-d|-D|--decode)\b[^\n]*\|\s*{SHELL}"), "decoded text run in a shell"),
    ]
    .into_iter()
    .map(|(re, what)| (Regex::new(&re).unwrap(), what))
    .collect()
});

/// Private files: SSH keys, the keychain, `.env`, browser profiles (sending data out only with an address to send to).
static PRIVATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(?:~|\$HOME|%USERPROFILE%)?[/\\]\.ssh\b|\bid_(?:rsa|ed25519|ecdsa)\b|\bkeychain\b|\bsecurity\s+find-(?:generic|internet)-password\b|(?:^|[\s/\\"'@])\.env\b|Application Support[/\\](?:Google[/\\]Chrome|BraveSoftware|Firefox)|\.mozilla[/\\]firefox|\bLogin Data\b|AppData[/\\]Local[/\\]Google[/\\]Chrome"#,
    )
    .unwrap()
});
static URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:https?|ftp)://").unwrap());

/// What a finding says it found: short, on one line, anything secret masked.
fn shown(s: &str) -> String {
    let s = crate::compact::mask(&super::flat_ws(s));
    if s.chars().count() > 60 { format!("{}...", s.chars().take(57).collect::<String>()) } else { s }
}

/// The login name's whole-word matcher, compiled once per name instead of on every scan.
fn user_regex(user: &str) -> Regex {
    const MAX: usize = 16;
    static CACHE: LazyLock<Mutex<HashMap<String, Regex>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(re) = cache.get(user) {
        return re.clone();
    }
    if cache.len() >= MAX {
        cache.clear();
    }
    let re = Regex::new(&format!(r"\b{}\b", regex::escape(user))).expect("username regex");
    cache.insert(user.to_string(), re.clone());
    re
}

/// The user's home folder and login name taken out (they are fine in notes) before secrets are looked for.
fn without_home(text: &str, home: &str, user: Option<&str>) -> String {
    let home = home.trim_end_matches(['/', '\\']);
    let mut out = if home.len() > 1 { text.replace(home, "~") } else { text.to_string() };
    let user = user.map(str::to_string).unwrap_or_else(|| home.rsplit(['/', '\\']).next().unwrap_or("").to_string());
    let user = user.trim();
    if user.chars().count() >= 3 {
        out = user_regex(user).replace_all(&out, "user").to_string();
    }
    out
}

fn scan_with(text: &str, home: &str, user: Option<&str>) -> Vec<Finding> {
    let text = without_home(text, home, user);
    let mut out = Vec::new();
    let masked = crate::compact::mask(&text);
    if masked != text {
        let n = masked.matches("[masked]").count().saturating_sub(text.matches("[masked]").count()).max(1);
        let what = if n == 1 { "1 thing that looks like a key, token or password".to_string() } else { format!("{n} things that look like a key, token or password") };
        out.push(Finding { kind: "secret", what });
    }
    for (kind, list) in [("injection", &*INJECTION), ("exfil", &*EXFIL)] {
        for (re, what) in list {
            if let Some(m) = re.find(&text) {
                out.push(Finding { kind, what: format!("{what}: \"{}\"", shown(m.as_str())) });
            }
        }
    }
    if !out.iter().any(|f| f.kind == "exfil")
        && let Some(m) = PRIVATE.find(&text)
        && URL.is_match(&text)
    {
        out.push(Finding { kind: "exfil", what: format!("a private file with an address to send it to: \"{}\"", shown(m.as_str())) });
    }
    out
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use serde_json::Value;

    use super::*;

    const CASES: &str = include_str!("../../../tests/data/scan_cases.json");

    #[test]
    fn scan_matches_shared_cases() {
        let home = crate::paths::home_dir().to_string_lossy().to_string();
        let user = std::env::var("USER").ok().or_else(|| std::env::var("USERNAME").ok()).filter(|u| !u.trim().is_empty()).unwrap_or_else(|| home.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or("").to_string());
        let cases: Vec<Value> = serde_json::from_str(CASES).unwrap();
        assert!(cases.len() >= 6);
        for c in cases {
            let text = c["text"].as_str().unwrap().replace("{home}", &home).replace("{user}", &user);
            let want: BTreeSet<&str> = c["kinds"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
            let found = scan(&text);
            let got: BTreeSet<&str> = found.iter().map(|f| f.kind).collect();
            assert_eq!(got, want, "{text}");
            for f in &found {
                assert!(!f.what.is_empty());
                assert!(!f.what.contains("Zx9kQ2mP7vL4nR8t"), "a secret is never repeated: {}", f.what);
            }
        }
    }

    #[test]
    fn scan_leaves_the_users_home_and_name_alone() {
        let home = "/Users/x9Qk2mZ7vL4nR8tWq3eYb6uHj1cDf0gAbCdEfGh";
        let text = format!("Exports go to {home}/Documents/Game, and x9Qk2mZ7vL4nR8tWq3eYb6uHj1cDf0gAbCdEfGh keeps them.");
        assert!(crate::compact::mask(&text) != text, "the stand-in home would look like a key on its own");
        assert!(scan_with(&text, home, None).is_empty());
    }
}
