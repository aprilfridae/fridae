//! Browser sign-in. Keep attempts and PKCE verifiers off disk. Only a pending
//! state can reach the helper through the public callback.
use crate::{
    agents::BUS,
    paths::{self, Start},
    shorts_publish, tts,
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::Write,
    process::Stdio,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

struct Attempt {
    time: Instant,
    platform: String,
    owner: String,
    verifier: String,
    state: String,
    phase: &'static str,
}
const TTL: Duration = Duration::from_secs(600);
static LOGINS: LazyLock<Mutex<HashMap<String, Attempt>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
fn failed() -> Value {
    json!({"ok":false,"error":"Could not finish sign-in. Check the server setup and try again."})
}
fn helper(body: Value) -> Value {
    let run = || -> Option<Value> {
        let mut cmd = paths::cli(&["promo", "account-login"]);
        cmd.env(
            "FRIDAE_SHORTS_CONNECTIONS_FILE",
            shorts_publish::connections_file(),
        )
        .env("FRIDAE_ELEVENLABS_FILE", tts::elevenlabs_file())
        .stdin(Stdio::piped())
        .stderr(Stdio::null())
        .stdout(Stdio::piped());
        let mut child = cmd.start().ok()?;
        let sent = child
            .stdin
            .take()?
            .write_all(&serde_json::to_vec(&body).ok()?);
        let reply = child.wait_with_output().ok()?;
        if sent.is_err() || !reply.status.success() || reply.stdout.len() > 16384 {
            return None;
        }
        serde_json::from_slice(&reply.stdout).ok()
    };
    run().unwrap_or_else(failed)
}

pub fn metadata() -> Option<Value> {
    if !crate::extensions::enabled("shorts") {
        return None;
    }
    let config = paths::private_dir().join("shorts-login.json");
    let origin = std::env::var("FRIDAE_SHORTS_ORIGIN").ok().or_else(|| {
        let v: Value = serde_json::from_slice(&std::fs::read(config).ok()?).ok()?;
        v["origin"].as_str().map(str::to_string)
    })?;
    let origin = origin.trim_end_matches('/');
    if !origin.strip_prefix("https://").is_some_and(|v| {
        !v.is_empty()
            && v.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".:-".contains(&b))
    }) {
        return None;
    }
    Some(
        json!({"client_id":format!("{origin}/.well-known/fridae-elevenlabs.json"),
        "client_name":"Fridae Shorts","redirect_uris":[format!("{origin}/shorts/callback")],
        "token_endpoint_auth_method":"none","grant_types":["authorization_code","refresh_token"],
        "response_types":["code"]}),
    )
}

pub fn api(body: &Value) -> Value {
    if !crate::extensions::enabled("shorts") {
        return json!({"ok":false,"error":"Enable Shorts first."});
    }
    let action = body["action"].as_str().unwrap_or("status");
    let id = body["attempt"].as_str().unwrap_or("");
    if matches!(action, "status" | "audio" | "disconnect") {
        return helper(
            json!({"action":action,"music":body["music"],"sound_effect":body["sound_effect"]}),
        );
    }
    {
        let mut sessions = LOGINS.lock().unwrap_or_else(|e| e.into_inner());
        sessions.retain(|_, s| s.time.elapsed() < TTL);
        if action == "cancel" || action == "poll" {
            let phase = sessions.get(id).map(|s| s.phase).unwrap_or("expired");
            if (action == "cancel" && phase == "waiting")
                || matches!(phase, "success" | "denied" | "failed")
            {
                sessions.remove(id);
            }
            return json!({"ok":true,"phase":phase});
        }
        if sessions.len() >= 12 {
            return failed();
        }
    }
    let p = body["platform"].as_str().unwrap_or("");
    let owner = body["owner"].as_str().unwrap_or("");
    if action != "start"
        || !matches!(p, "youtube" | "tiktok" | "instagram" | "elevenlabs")
        || owner.len() > 160
    {
        return failed();
    }
    let state = paths::random_hex(2);
    let verifier = paths::random_hex(4);
    let client_id = paths::random_hex(2);
    let result = helper(json!({"action":"start","platform":p,"verifier":verifier,"state":state}));
    if result["ok"] != true {
        return failed();
    }
    LOGINS.lock().unwrap_or_else(|e| e.into_inner()).insert(
        client_id.clone(),
        Attempt {
            time: Instant::now(),
            platform: p.into(),
            owner: owner.into(),
            phase: "waiting",
            verifier,
            state,
        },
    );
    json!({"ok":true,"attempt":client_id,"url":result["url"]})
}

fn claim(
    sessions: &mut HashMap<String, Attempt>,
    state: &str,
    code: &str,
) -> Option<(String, Value)> {
    if state.is_empty() || state.len() > 128 || code.len() > 4096 {
        return None;
    }
    let (id, s) = sessions
        .iter_mut()
        .find(|(_, s)| s.phase == "waiting" && s.time.elapsed() < TTL && s.state == state)?;
    s.phase = if code.is_empty() {
        "denied"
    } else {
        "exchanging"
    };
    let verifier = std::mem::take(&mut s.verifier);
    Some((
        id.clone(),
        json!({"action":"finish","platform":s.platform,"verifier":verifier,"owner":s.owner,"code":code}),
    ))
}
pub fn callback(state: &str, code: &str) -> bool {
    if !crate::extensions::enabled("shorts") {
        return false;
    }
    let Some((id, input)) = claim(
        &mut LOGINS.lock().unwrap_or_else(|e| e.into_inner()),
        state,
        code,
    ) else {
        return false;
    };
    if code.is_empty() {
        return false;
    }
    let ok = helper(input)["ok"] == true;
    if let Some(s) = LOGINS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_mut(&id)
    {
        s.phase = if ok { "success" } else { "failed" };
    }
    if ok {
        BUS.put("shorts_connections", json!({"action":"linked"}));
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_callback_per_attempt() {
        let mut sessions = HashMap::from([(
            "id".into(),
            Attempt {
                time: Instant::now(),
                platform: "youtube".into(),
                owner: "expected".into(),
                verifier: "verifier".into(),
                state: "nonce".into(),
                phase: "waiting",
            },
        )]);
        assert!(claim(&mut sessions, "", "code").is_none());
        assert!(claim(&mut sessions, "unrelated", "code").is_none());
        let (_, v) = claim(&mut sessions, "nonce", "code").unwrap();
        assert_eq!(v["owner"], "expected");
        assert_eq!(v["verifier"], "verifier");
        assert!(claim(&mut sessions, "nonce", "code").is_none());
        let sess = sessions.get_mut("id").unwrap();
        sess.phase = "waiting";
        sess.time = Instant::now() - TTL;
        assert!(claim(&mut sessions, "nonce", "code").is_none());
    }
}
