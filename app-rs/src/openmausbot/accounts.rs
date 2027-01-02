//! Which account a Bot's AI runs on. Fridae keeps the accounts (`crate::accounts`), each in a folder of its own. To the engine an
//! account is a provider of its own ("instance"), and a Bot names the one it runs on. So an account that was picked for a Bot has one
//! there, which starts the AI's program on that account's folder: nothing is copied, a new sign-in counts for both, and two accounts
//! never share a program or a conversation.
//!
//! | AI | what makes it that account |
//! |---|---|
//! | Claude | `CLAUDE_CONFIG_DIR`, by the engine's own `configDir` |
//! | ChatGPT | `CODEX_HOME` |
//! | Antigravity | the engine's profile for it, whose sign-in is a link to fridae's |
//! | OpenCode | `XDG_DATA_HOME`, `XDG_STATE_HOME`, `XDG_CACHE_HOME` |
//! | Cursor | `XDG_CONFIG_HOME`, with the sign-in in a file; the engine doesn't know Cursor, which speaks ACP like others that it knows |
//!
//! The user's own account is the engine's own provider where that runs on the same sign-in, and one like the others where not.
//! An account that can't be used is an error that says so. Nothing else is used in its place.
use super::{guard, talk};
use crate::accounts;
use crate::prelude::*;

pub const ANTIGRAVITY: &str = "gemini";
const TOKEN: &str = "antigravity-oauth-token";
/// What the ids of ours begin with. The engine chooses none of those by itself (`guard::ACCOUNTS`).
const OURS: &str = "fridae-";

type Account = (String, String);
/// What the engine was last told of each account, since it or fridae started.
static TOLD: Mutex<BTreeMap<String, Value>> = Mutex::new(BTreeMap::new());
/// How often an account was signed in anew since fridae started: what runs on it still has the sign-in from before.
static RENEWED: Mutex<BTreeMap<Account, u32>> = Mutex::new(BTreeMap::new());

fn data() -> PathBuf {
    #[cfg(test)]
    return paths::test_dir("omb-data");
    #[cfg(not(test))]
    super::dir().join("data")
}
/// As the user knows it.
pub(super) fn label(ai: &str) -> &'static str { match ai { "claude" => "Claude", "chatgpt" => "ChatGPT", "gemini" => "Antigravity", "opencode" => "OpenCode", "cursor" => "Cursor", _ => "that AI" } }
/// `account`: fridae's name for an added one (it begins with its AI's), "" for the user's own.
fn id_of(ai: &str, account: &str) -> String { if account.is_empty() { format!("{OURS}{ai}-own") } else { format!("{OURS}{account}") } }
fn profile(id: &str) -> PathBuf { data().join("providers/antigravity").join(paths::sha256(id)).join("antigravity-acp") }

/// Antigravity's sign-ins as the engine has them: no chat of fridae's may read those either.
pub fn sign_in_files() -> Vec<PathBuf> {
    fs::read_dir(data().join("providers/antigravity")).into_iter().flatten().flatten().map(|e| e.path().join("antigravity-acp").join(TOKEN)).collect()
}
fn token_of(account: &str) -> Option<PathBuf> {
    let at = if account.is_empty() { Some(crate::antigravity::data_dir()) } else { crate::antigravity::conversations_of(Some(account)) };
    at.map(|d| d.join(TOKEN)).filter(|f| f.is_file())
}

/// Why no Bot can run on an account now, for the user. (One whose sign-in is not known yet, as just after a start, is tried.)
pub fn usable(ai: &str, account: &str) -> Result {
    let (ai_, token) = (label(ai), ai != ANTIGRAVITY || token_of(account).is_some());
    if account.is_empty() {
        if crate::signin::known_out(ai) || !token { bail!("Your own {ai_} account isn't signed in on this server, so the Bot can't run on it. Sign in under Settings, Connections, or pick another account under the message box."); }
        return Ok(());
    }
    let Some(n) = accounts::position(ai, account) else { bail!("The {ai_} account picked for this Bot is not set up any more. Pick another one under the message box.") };
    if !token || accounts::signed_out_of(ai, account) { bail!("{ai_} account {n}, picked for this Bot, isn't signed in. Sign it in under Settings, Connections, or pick another one under the message box."); }
    Ok(())
}

/// The engine's own provider, where it runs on the user's own sign-in.
fn engines_own(ai: &str) -> Option<&'static str> {
    match ai {
        "claude" if accounts::users_claude() == paths::home_dir().join(".claude") => Some("claude"),
        "chatgpt" if accounts::users_codex() == paths::home_dir().join(".codex") => Some("codex"),
        "opencode" => Some("opencodeGo"),
        _ => None,
    }
}
/// The folders an AI's program finds an account in, as fridae's own chats have them.
fn places(ai: &str, account: &str) -> Result<Map<String, Value>> {
    let mut cmd = Command::new(ai);
    if !account.is_empty() && !accounts::env_of(&mut cmd, ai, Some(account)) { bail!("The folder of that {} account is not there. Remove the account under Settings, Connections, and add it again.", label(ai)); }
    Ok(cmd.get_envs().filter_map(|(k, v)| Some((k.to_str()?, v?.to_str()?))).filter(|(k, _)| k.starts_with("XDG_") || matches!(*k, "CODEX_HOME" | "CLAUDE_CONFIG_DIR" | "AGENT_CLI_CREDENTIAL_STORE")).map(|(k, v)| (k.to_string(), json!(v))).collect())
}
/// An account as the engine is told of it.
fn entry(ai: &str, account: &str, base: &Path) -> Result<Value> {
    let mut env = if ai == ANTIGRAVITY { Map::new() } else { places(ai, account)? };
    let (driver, config) = match ai {
        "claude" => ("claudeAgent", json!({"configDir": env.remove("CLAUDE_CONFIG_DIR").unwrap_or_else(|| json!(accounts::users_claude()))})),
        "chatgpt" => { env.entry("CODEX_HOME").or_insert_with(|| json!(accounts::users_codex())); ("codex", json!({})) }
        "gemini" => ("antigravityAgent", Some(guard::agy(base)).nonempty().map_or_else(|| json!({}), |cli| json!({"cli": cli}))),
        "opencode" => ("opencodeGo", json!({})),
        "cursor" => {
            // (not fridae's own folders: what its chats may do there is no rule for a Bot)
            let at = data().join("providers/cursor").join(id_of(ai, account));
            for (k, dir) in [("CURSOR_CONFIG_DIR", "config"), ("CURSOR_DATA_DIR", "data")] { env.insert(k.into(), json!(at.join(dir))); }
            ("customAcp", json!({"cli": "cursor-agent acp", "versionCommand": "cursor-agent --version"}))
        }
        _ => bail!("{} has only the one account here.", label(ai)),
    };
    // (the wrapper of OpenCode's program sets fridae's own folders but for this)
    env.insert("FRIDAE_ACCOUNT".into(), json!(id_of(ai, account)));
    if let Some(n) = lock(&RENEWED).get(&(ai.to_string(), account.to_string())) { env.insert("FRIDAE_SIGN_IN".into(), json!(n.to_string())); }
    Ok(json!({"driver": driver, "displayName": label(ai), "config": config, "environment": env}))
}

/// The engine's provider for an account, made when there is none.
pub(super) fn instance(ai: &str, account: &str) -> Result<String> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = lock(&ONE);
    usable(ai, account)?;
    if account.is_empty() && let Some(own) = engines_own(ai) { return Ok(own.into()); }
    if guard::accounts_off() { bail!("Accounts can't be picked for Bots with this version of their engine."); }
    let (id, what) = (id_of(ai, account), entry(ai, account, &super::dir())?);
    if ai == ANTIGRAVITY { link(&id, &token_of(account).ok_or("Its sign-in is gone.")?)?; }
    let there = || -> Result<bool> { Ok(talk::ask("GET", "/api/instances", None)?["instances"].as_array().into_iter().flatten().any(|i| i["instanceId"] == id.as_str())) };
    if lock(&TOLD).get(&id) == Some(&what) && there()? { return Ok(id); }
    tell(&id, Some(&what))?;
    Ok(id)
}
/// Said again, the same changes nothing there. Anything else ends what runs on that account first.
fn tell(id: &str, what: Option<&Value>) -> Result {
    let body = json!({"instanceId": id, "entry": what});
    for n in 0.. {
        match talk::ask_with("/api/instances/fridae", &body, 120) {
            // (it changes one at a time)
            Err(e) if n < 5 && e.contains("already being updated") => sleep(millis(600)),
            Err(e) => return Err(e),
            Ok(_) => break,
        }
    }
    let mut told = lock(&TOLD);
    match what { Some(w) => { told.insert(id.into(), w.clone()); } None => { told.remove(id); } }
    Ok(())
}
/// The engine's sign-in is fridae's own. agy may have put a file of its own in the link's place when it renewed it.
fn link(id: &str, file: &Path) -> Result {
    const NO: &str = "The Bots' engine could not be given that account";
    let (dir, new) = (profile(id), format!(".fridae-{}", paths::random_hex(1)));
    let at = dir.join(TOKEN);
    if fs::read_link(&at).is_ok_and(|to| to == file) { return Ok(()); }
    fs::create_dir_all(&dir).context(NO)?;
    #[cfg(unix)]
    { paths::set_mode(&dir, 0o700); std::os::unix::fs::symlink(file, dir.join(&new)).context(NO)?; }
    #[cfg(not(unix))]
    bail!("{NO}: that works on a Linux server only.");
    #[allow(unreachable_code)]
    fs::rename(dir.join(new), at).context(NO)
}

/// An account was signed in anew (None: the user's own). What runs on it goes on with the new sign-in from the next message.
pub fn signed_in_again(ai: &str, account: Option<&str>) { *lock(&RENEWED).entry((ai.into(), account.unwrap_or_default().into())).or_default() += 1; }
/// An account is being removed: nothing there runs on it any more, and a Bot that is set to it has none.
pub fn removed(account: &str) {
    if account.is_empty() || !super::on() { return; }
    forget(&format!("{OURS}{account}"));
}
fn forget(id: &str) {
    let _ = fs::remove_file(profile(id).join(TOKEN));
    if let Err(e) = tell(id, None) { eprintln!("[openmausbot] a removed account: {e}"); }
}
/// The engine has just started: it keeps what it was told, also of accounts that were removed while it was off.
pub(super) fn came_on() {
    lock(&TOLD).clear();
    let Ok(all) = talk::ask("GET", "/api/instances", None) else { return };
    let kept: Vec<String> = accounts::AIS.iter().flat_map(|ai| accounts::list(ai).into_iter().chain([String::new()]).map(|a| id_of(ai, &a))).collect();
    for id in all["instances"].as_array().into_iter().flatten().filter_map(|i| i.str("instanceId")).filter(|i| i.starts_with(OURS) && !kept.iter().any(|k| k == i)) { forget(id); }
}
