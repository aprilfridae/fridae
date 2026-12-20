//! Official first-party plugins use declarative packages. The implementation of each
//! capability ships with the host. No downloaded paths, commands or JavaScript run.
use crate::{
    agents::BUS,
    paths,
    plugin_registry::{
        dispatch,
        sdk::{Context, Event, Reply},
    },
};
use serde_json::{Value, json};
use std::{
    fs,
    sync::{LazyLock, Mutex},
    thread,
    time::Duration,
};

const FEED: &str =
    "https://api.github.com/repos/aprilfridae/fridae-plugins/contents/catalog.json?ref=main";
fn bundled() -> Value {
    serde_json::from_str(include_str!("../../official-plugins/catalog.json")).unwrap()
}
fn verify(c: &Value) -> Result<(), String> {
    let approved = bundled();
    if *c == approved {
        return Ok(());
    }
    let invalid =
        "Unrecognized or incompatible plugin catalog. Keeping the last verified packages.";
    if c["schema"] != 1
        || c["packages"].as_object().map(|o| o.len())
            != approved["packages"].as_object().map(|o| o.len())
    {
        return Err(invalid.into());
    }
    for (id, p) in approved["packages"].as_object().unwrap() {
        let candidate = &c["packages"][id];
        if candidate["hostApi"] != 1
            || candidate["version"].as_u64().unwrap_or(0) < 1
            || ["capabilities", "jobs", "settings", "name"]
                .iter()
                .any(|k| candidate[*k] != p[*k])
        {
            return Err(invalid.into());
        }
    }
    // A different release requires the host's trusted release key and a detached
    // signature over a domain-separated canonical package map. Never trust a feed key.
    let key =
        crate::ed25519_verify::decode_hex::<32>(env!("FRIDAE_UPDATE_PUBKEY")).ok_or(invalid)?;
    let sig = c["signature"]
        .as_str()
        .and_then(crate::ed25519_verify::decode_hex::<64>)
        .ok_or(invalid)?;
    let message = format!("fridae-plugins-v1\n{}\n", c["packages"]);
    if !crate::ed25519_verify::verify(&key, message.as_bytes(), &sig) {
        return Err(invalid.into());
    }
    Ok(())
}

fn download() -> Result<Value, String> {
    let http = crate::vault_sync::build_http_agent(12);
    let mut req = http
        .get(FEED)
        .header("User-Agent", "Fridae-Plugins")
        .header("Accept", "application/vnd.github.raw+json");
    // Only the fixed GitHub API endpoint, never a redirect or a package-supplied URL.
    if let Some(token) = crate::shared_env::host_github_token() {
        req = req.header("Authorization", format!("Bearer {token}"));
    }
    let mut r = req
        .call()
        .map_err(|_| "Could not reach the official repository. Bundled plugins are available.")?;
    if r.status().as_u16() != 200 {
        return Err("The official feed is unavailable. Using the last verified catalog.".into());
    }
    let c = r
        .body_mut()
        .with_config()
        .limit(65536)
        .read_json::<Value>()
        .map_err(|_| "Invalid plugin catalog.")?;
    verify(&c)?;
    Ok(c)
}

fn initial(existing: bool) -> Value {
    let catalog = bundled();
    let mut s = json!({"schema":1,"installs":{},"active":{},"method":"auto","paused":false,"catalog":catalog,
        "options":{"guides":true,"skills":true,"studioPlay":true,"studioLogs":true,"auto":true}});
    if existing {
        for id in ["vault", "shorts", "roblox"] {
            change(&mut s, &json!({"action":"install","id":id})).unwrap();
        }
    }
    s
}
fn file() -> std::path::PathBuf {
    paths::work("official-plugins.json")
}
fn save(s: &Value) -> Result<(), String> {
    paths::write_atomic_file(&file(), s.to_string().as_bytes(), true)
        .map_err(|e| format!("Could not save plugins. {e}"))
}
fn registry_changed(old: &Value, approved: &Value) -> bool {
    let Some(before) = old["packages"].as_object() else {
        return false;
    };
    let current = approved["packages"].as_object().unwrap();
    old["schema"] == 1
        && ["vault", "roblox", "shorts"]
            .iter()
            .all(|id| before.contains_key(*id))
        && (before.len() != current.len() || before.keys().any(|id| !current.contains_key(id)))
        && before
            .iter()
            .all(|(id, p)| current.get(id).is_none_or(|next| next == p))
}

fn load() -> Result<Value, String> {
    match fs::read(file()) {
        Ok(bytes) => {
            let mut s: Value = serde_json::from_slice(&bytes)
                .map_err(|_| "Plugin state is damaged. The file was kept.")?;
            if s["schema"] != 1
                || !s["installs"].is_object()
                || !s["active"].is_object()
                || !s["paused"].is_boolean()
                || !s["options"].is_object()
                || ["preferences", "data"]
                    .iter()
                    .any(|k| !s[*k].is_null() && !s[*k].is_object())
            {
                return Err("Unknown plugin state. The file was kept.".into());
            }
            // A host upgrade can replace a previously pinned bundle. Only the
            // saved installation choices survive, never descriptors from disk.
            if verify(&s["catalog"]).is_err() {
                let approved = bundled();
                let older = approved["packages"]
                    .as_object()
                    .unwrap()
                    .iter()
                    .any(|(id, p)| {
                        s["catalog"]["packages"][id]["version"]
                            .as_u64()
                            .is_some_and(|n| Some(n) < p["version"].as_u64())
                    });
                // Local authors often add or retire a development plugin between
                // builds. Use only this binary's definitions. Never adopt a
                // changed descriptor for an existing ID from the saved file.
                if !older && !registry_changed(&s["catalog"], &approved) {
                    return Err("Plugin catalog failed verification. The file was kept.".into());
                }
                // A removed module cannot execute. Its preferences and saved
                // data remain available if the user installs it again later.
                s["installs"]
                    .as_object_mut()
                    .unwrap()
                    .retain(|id, _| approved["packages"][id].is_object());
                s["catalog"] = approved;
                s["active"] = json!({});
                let ids = s["installs"]
                    .as_object()
                    .unwrap()
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>();
                for id in ids {
                    s["active"][&id] = s["catalog"]["packages"][&id].clone();
                }
            }
            for (id, state) in s["installs"].as_object().unwrap() {
                if !matches!(state.as_str(), Some("on" | "off"))
                    || s["active"][id] != s["catalog"]["packages"][id]
                    || !s["active"][id].is_object()
                    || ["preferences", "data"]
                        .iter()
                        .any(|k| !s[*k][id].is_null() && !s[*k][id].is_object())
                {
                    return Err("Invalid installed package. The file was kept.".into());
                }
            }
            Ok(s)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let existing = cfg!(test)
                || !crate::projects::saved_paths().is_empty()
                || paths::shorts_panel_on()
                || crate::shorts_publish::schedules_file().is_file()
                || crate::shorts_publish::connections_file().is_file()
                || paths::work("promo-cards").is_dir()
                || crate::vault_sync::status()["installed"] == true
                || paths::PATHS
                    .home
                    .join("Knowledge/.fridae-vault/shipped.json")
                    .exists();
            let s = initial(existing);
            save(&s)?;
            Ok(s)
        }
        Err(e) => Err(format!("Cannot read plugin settings. {e}")),
    }
}
static STATE: LazyLock<Mutex<Result<Value, String>>> = LazyLock::new(|| Mutex::new(load()));
fn read<T>(f: impl FnOnce(&Value) -> T) -> Option<T> {
    STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .ok()
        .map(f)
}
fn provides(s: &Value, id: &str, capability: &str) -> bool {
    s["installs"][id] == "on"
        && s["active"][id]["capabilities"]
            .as_array()
            .is_some_and(|items| items.iter().any(|v| v == capability))
}
pub fn enabled(id: &str) -> bool {
    read(|s| s["installs"][id] == "on" && s["active"][id].is_object()).unwrap_or(false)
}
pub fn job(id: &str, job: &str) -> bool {
    read(|s| {
        s["installs"][id] == "on"
            && s["active"][id]["jobs"]
                .as_array()
                .is_some_and(|jobs| jobs.iter().any(|item| item == job))
    })
    .unwrap_or(false)
}
pub fn option(id: &str) -> bool {
    read(|s| s["options"][id] == true).unwrap_or(false)
}
pub fn publishing() -> bool {
    read(|s| provides(s, "shorts", "publish") && s["paused"] == false).unwrap_or(false)
}
pub fn method() -> String {
    read(|s| s["method"].as_str().unwrap_or("auto").to_owned()).unwrap_or_else(|| "auto".into())
}
fn describe(s: &Value) -> Value {
    let mut v = json!({"ok":true,"sdk":1,"preferences":s["preferences"],"installs":s["installs"],"options":s["options"],"method":s["method"],"paused":s["paused"],
        "packages":s["catalog"]["packages"],"revision":s["revision"].as_u64().unwrap_or(0)});
    v["feed"] = json!(s["checked"].as_bool().unwrap_or(false));
    v
}
pub fn status() -> Value {
    match &*STATE.lock().unwrap_or_else(|e| e.into_inner()) {
        Ok(s) => describe(s),
        Err(e) => json!({"ok":false,"error":e}),
    }
}

fn change(s: &mut Value, b: &Value) -> Reply {
    let id = b["id"].as_str().unwrap_or("");
    let action = b["action"].as_str().unwrap_or("");
    // The two global controls belong to the host. Pre-SDK clients use flat
    // option names and resume. Route those requests through the same handlers.
    match action {
        "method" if matches!(b["value"].as_str(), Some("git" | "jj" | "auto")) => {
            s["method"] = b["value"].clone();
            return Ok(Value::Null);
        }
        "option" if id == "auto" && b["value"].is_boolean() => {
            s["options"]["auto"] = b["value"].clone();
            return Ok(Value::Null);
        }
        "option" => {
            let owner = match id {
                "guides" | "skills" => "vault",
                "studioPlay" | "studioLogs" => "roblox",
                _ => return Err("Unknown setting.".into()),
            };
            return change(
                s,
                &json!({"action":"invoke","id":owner,"command":"configure","input":{"key":id,"value":b["value"]}}),
            );
        }
        "resume" if id == "shorts" => {
            return change(s, &json!({"action":"invoke","id":id,"command":"resume"}));
        }
        _ => {}
    }
    if !s["catalog"]["packages"][id].is_object() {
        return Err("Unknown plugin.".into());
    }
    let event = match action {
        "install" if s["installs"][id].is_null() => {
            s["active"][id] = s["catalog"]["packages"][id].clone();
            s["installs"][id] = json!("on");
            Event::Installed
        }
        "enable" if s["installs"][id] == "off" => {
            s["installs"][id] = json!("on");
            Event::Enabled
        }
        "disable" if s["installs"][id] == "on" => {
            s["installs"][id] = json!("off");
            Event::Disabled
        }
        "remove" if !s["installs"][id].is_null() => {
            s["installs"].as_object_mut().unwrap().remove(id);
            s["active"].as_object_mut().unwrap().remove(id);
            Event::Removed
        }
        "invoke" if s["installs"][id] == "on" => {
            let name = b["command"]
                .as_str()
                .filter(|n| !n.is_empty() && n.len() <= 64)
                .ok_or("Invalid plugin command.")?;
            if b["input"].to_string().len() > 65536 {
                return Err("Plugin input exceeds 64 KiB.".into());
            }
            Event::Command {
                name,
                input: &b["input"],
            }
        }
        _ => return Err("That plugin action is unavailable. Refresh Settings.".into()),
    };
    dispatch(&mut Context::new(id, s), event)
}

fn apply(b: &Value) -> Result<Value, String> {
    let catalog = if b["action"] == "check" {
        Some(download()?)
    } else {
        None
    };
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let state = guard.as_mut().map_err(|e| e.clone())?;
    let mut next = state.clone();
    let mut reply = Value::Null;
    if let Some(c) = catalog {
        if b["automatic"] == true && next["options"]["auto"] != true {
            return Ok(describe(state));
        }
        for (id, p) in c["packages"].as_object().unwrap() {
            if p["version"].as_u64() < next["catalog"]["packages"][id]["version"].as_u64() {
                return Err("Older plugin catalog rejected.".into());
            }
            if !next["installs"][id].is_null() {
                next["active"][id] = p.clone();
            }
        }
        next["catalog"] = c;
        next["checked"] = json!(true);
    } else {
        reply = change(&mut next, b)?;
    }
    next["revision"] = json!(state["revision"].as_u64().unwrap_or(0) + 1);
    save(&next)?;
    *state = next;
    let mut result = describe(state);
    drop(guard);
    BUS.put("official_plugins", result.clone());
    // Command responses belong to the caller, never the global event stream.
    result["result"] = reply;
    // First install retrieves only the managed public library. Never replace
    // personal notes or overwrite custom skills. Offline installs can retry.
    if b["id"] == "vault"
        && b["action"] == "install"
        && crate::vault_sync::status()["installed"] != true
    {
        thread::spawn(|| {
            if job("vault", "vault-sync") {
                let _ = crate::vault_sync::handle(&json!({"action":"install"}));
                BUS.put("vault_sync", crate::vault_sync::status());
            }
        });
    }
    Ok(result)
}
pub fn handle(b: &Value) -> Value {
    apply(b).unwrap_or_else(|e| json!({"ok":false,"error":e}))
}

pub fn blocked(path: &str, body: &Value) -> Option<&'static str> {
    if (path.starts_with("/api/promo") || path.starts_with("/api/shorts")) && !enabled("shorts") {
        return Some("Enable Shorts in Settings → Plugins.");
    }
    if path == "/api/shorts/schedule"
        && !body.is_null()
        && !matches!(body["action"].as_str(), Some("cancel" | "delete"))
        && !publishing()
    {
        return Some("Posting is paused. Review the schedule and resume in Settings → Shorts.");
    }
    if path == "/api/plugin" && !enabled("roblox") {
        return Some("Enable Roblox in Settings → Plugins.");
    }
    if path == "/api/vault-sync" && !enabled("vault") {
        return Some("Enable Fridae Vault in Settings → Plugins.");
    }
    if matches!(path, "/api/new" | "/api/project") {
        let kind = body["kind"].as_str().unwrap_or("");
        if crate::projects::kind_word(Some(kind)) == Some("game") && !enabled("roblox") {
            return Some("Install or enable Roblox first.");
        }
        if (kind.trim().eq_ignore_ascii_case("shorts")
            || body["shorts"] == true
            || body["action"] == "shorts" && body["on"] == true)
            && !enabled("shorts")
        {
            return Some("Install or enable Shorts first.");
        }
    }
    None
}

pub fn start() {
    let _ = status();
    thread::spawn(|| {
        loop {
            thread::sleep(Duration::from_secs(45));
            if option("auto")
                && read(|s| s["active"].as_object().is_some_and(|m| !m.is_empty())) == Some(true)
            {
                let _ = apply(&json!({"action":"check","automatic":true}));
            }
            thread::sleep(Duration::from_secs(6 * 3600));
        }
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migration_and_short_pause_survive_reinstall() {
        let mut fresh = initial(false);
        assert_eq!(fresh["installs"], json!({}));
        let old = initial(true);
        assert_eq!(old["installs"]["shorts"], "on");
        assert!(change(&mut fresh, &json!({"action":"enable","id":"shorts"})).is_err());
        for a in ["install", "disable", "enable", "remove", "install"] {
            change(&mut fresh, &json!({"action":a,"id":"shorts"})).unwrap();
        }
        assert_eq!(fresh["paused"], true);
        assert_eq!(fresh["installs"]["shorts"], "on");
        change(&mut fresh, &json!({"action":"resume","id":"shorts"})).unwrap();
        assert_eq!(fresh["paused"], false);
        assert!(change(&mut fresh, &json!({"action":"install","id":"../test"})).is_err());
        assert!(change(&mut fresh, &json!({"action":"method","value":"unknown"})).is_err());
    }
    #[test]
    fn a_local_build_can_add_and_retire_a_plugin_without_trusting_overrides() {
        let base = bundled();
        let mut extra = base.clone();
        extra["packages"]["test-extra"] = json!({"name":"Test"});
        assert!(registry_changed(&base, &extra));
        assert!(registry_changed(&extra, &base));
        assert!(!registry_changed(&base, &base));
        extra["packages"]["vault"]["jobs"] = json!(["another-job"]);
        assert!(!registry_changed(&extra, &base));
    }

    #[test]
    fn reject_unapproved_catalog() {
        let mut c = bundled();
        assert!(verify(&c).is_ok());
        c["packages"]["shorts"]["capabilities"] = json!(["exec"]);
        assert!(verify(&c).is_err());
    }
}

#[cfg(test)]
mod sdk_tests {
    use super::*;
    #[test]
    fn sdk_scopes_commands_and_keeps_private_state_out_of_status() {
        let mut s = initial(false);
        let set = json!({"action":"invoke","id":"vault","command":"configure","input":{"key":"guides","value":false}});
        assert!(change(&mut s, &set).is_err());
        for id in ["vault", "roblox", "shorts"] {
            change(&mut s, &json!({"action":"install","id":id})).unwrap();
        }
        change(&mut s, &set).unwrap();
        assert_eq!(s["options"]["guides"], false);
        let mut wrong = set.clone();
        wrong["id"] = json!("roblox");
        assert!(change(&mut s, &wrong).is_err());
        wrong["input"]["key"] = json!("studioLogs");
        change(&mut s, &wrong).unwrap();
        assert_eq!(s["options"]["studioLogs"], false);
        change(&mut s, &json!({"action":"disable","id":"vault"})).unwrap();
        assert!(change(&mut s, &set).is_err());
        assert!(
            change(
                &mut s,
                &json!({"action":"option","id":"guides","value":true})
            )
            .is_err()
        );
        change(&mut s, &json!({"action":"remove","id":"shorts"})).unwrap();
        assert_eq!(s["paused"], true);
        let resume = json!({"action":"invoke","id":"shorts","command":"resume"});
        assert!(change(&mut s, &resume).is_err());
        change(&mut s, &json!({"action":"install","id":"shorts"})).unwrap();
        change(&mut s, &resume).unwrap();
        assert_eq!(s["paused"], false);
        assert!(
            change(
                &mut s,
                &json!({"action":"invoke","id":"roblox","command":"resume"})
            )
            .is_err()
        );
        s["data"] = json!({"vault":{"test":"private fixture"}});
        assert!(!describe(&s).to_string().contains("private fixture"));
    }
}
