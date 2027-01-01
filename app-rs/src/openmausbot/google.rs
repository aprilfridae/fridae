//! Which Google account a Bot's Antigravity runs on. Fridae keeps the accounts (`accounts`); the engine has one sign-in of its own
//! for each account it is told of, in a folder of its own, and a Bot names the one it runs on. So each of fridae's accounts that was
//! picked for a Bot has an account there, and its sign-in there is a link to fridae's own: nothing is copied, a new sign-in counts for
//! both, and two accounts never share a program, a conversation or a file.
//!
//! An account that can't be used is an error that says so. Nothing else is used in its place.
use super::{guard, talk};
use crate::accounts;
use crate::prelude::*;

/// What fridae calls Antigravity.
pub const AI: &str = "gemini";
/// The engine's own, that a Bot runs on when nobody picked an account.
pub(super) const DEFAULT: &str = "antigravity";
const DRIVER: &str = "antigravityAgent";
const TOKEN: &str = "antigravity-oauth-token";
/// The name of one that is being made: it has no sign-in yet, and no Bot is on it.
const NEW: &str = "fridae new";

/// The accounts that were signed in anew: what the engine runs on them still has the sign-in from before.
static CHANGED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn data() -> PathBuf {
    #[cfg(test)]
    return paths::test_dir("omb-data");
    #[cfg(not(test))]
    super::dir().join("data")
}
/// What an account is called there. `account`: fridae's name for an added one, "" for the user's own.
fn called(account: &str) -> String { format!("fridae {} ", if account.is_empty() { "own" } else { account }) }
fn folder(instance: &str) -> PathBuf { data().join("providers/antigravity").join(paths::sha256(instance)).join("antigravity-acp") }

/// The sign-ins as the engine has them: no chat of fridae's may read those either.
pub fn sign_in_files() -> Vec<PathBuf> {
    fs::read_dir(data().join("providers/antigravity")).into_iter().flatten().flatten().map(|e| e.path().join("antigravity-acp").join(TOKEN)).collect()
}

/// Where the sign-in of an account is, or why no Bot can run on it now, for the user.
pub fn sign_in(account: &str) -> Result<PathBuf> {
    if account.is_empty() {
        let file = crate::antigravity::data_dir().join(TOKEN);
        if crate::signin::known_out(AI) || !file.is_file() { bail!("Your own Antigravity account isn't signed in on this server, so the Bot can't run on it. Sign in under Settings, Connections, or pick another account under the message box."); }
        return Ok(file);
    }
    let Some(n) = accounts::position(AI, account) else { bail!("The Antigravity account picked for this Bot is not set up any more. Pick another one under the message box.") };
    // (one that is not known yet, as just after a start, is tried: Google says what it is)
    let file = crate::antigravity::conversations_of(Some(account)).map(|d| d.join(TOKEN)).filter(|f| f.is_file() && !accounts::signed_out_of(AI, account));
    file.ok_or_else(|| format!("Antigravity account {n}, picked for this Bot, isn't signed in. Sign it in under Settings, Connections, or pick another one under the message box.").into())
}

/// The engine's account for one of fridae's, made when there is none.
pub(super) fn instance(account: &str) -> Result<String> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = lock(&ONE);
    let file = sign_in(account)?;
    if guard::accounts_spread() { bail!("Accounts can't be picked for Bots with this version of their engine."); }
    let all = talk::ask("GET", "/api/instances", None)?;
    if let Some(id) = find(&all, &called(account)) {
        link(&id, &file)?;
        let with = all["instances"].as_array().into_iter().flatten().find(|i| i["instanceId"] == id.as_str()).map(|i| i.text("cli"));
        if with != Some(program().as_str()) || lock(&CHANGED).iter().any(|a| a == account) { start_over(&id, account)?; }
        return Ok(id);
    }
    // (one that fridae was closed over while it was made is taken up again)
    let id = match find(&all, NEW) {
        Some(id) => id,
        None => patiently(|| talk::ask_with("/api/instances/antigravity-accounts", &json!({"displayName": NEW, "sourceInstanceId": DEFAULT}), 120))?.str("instanceId").nonempty().filter(|i| i.is_plain("-_")).ok_or("The Bots' engine could not add that account.")?.to_string(),
    };
    link(&id, &file)?;
    start_over(&id, account)?;
    Ok(id)
}
fn program() -> String { guard::agy(&super::dir()) }
fn find(all: &Value, name: &str) -> Option<String> {
    all["instances"].as_array()?.iter().find(|i| i["driverKind"] == DRIVER && i.text("displayName").starts_with(name))?.str("instanceId").filter(|i| i.is_plain("-_")).owned()
}
/// What runs on it ends, and what the engine knew of its sign-in is asked anew: a new name does that. It also says which agy it is.
fn start_over(id: &str, account: &str) -> Result {
    patiently(|| talk::ask("PATCH", &format!("/api/instances/{id}"), Some(json!({"displayName": called(account) + &paths::random_hex(1)[..8], "cli": program()}))))?;
    lock(&CHANGED).retain(|a| a != account);
    Ok(())
}
/// The engine changes one account at a time, and says no meanwhile.
fn patiently(f: impl Fn() -> Result<Value>) -> Result<Value> {
    for _ in 0..5 { match f() { Err(e) if e.contains("already being updated") => sleep(millis(600)), done => return done } }
    f()
}
/// The engine's sign-in is fridae's own. agy may have put a file of its own in the link's place when it renewed it.
fn link(id: &str, file: &Path) -> Result {
    const NO: &str = "The Bots' engine could not be given that account";
    let (dir, new) = (folder(id), format!(".fridae-{}", paths::random_hex(4)));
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
pub fn signed_in_again(account: Option<&str>) {
    let account = account.unwrap_or_default().to_string();
    let mut all = lock(&CHANGED);
    if !all.contains(&account) { all.push(account); }
}
/// An account was removed: nothing there runs on it any more.
pub fn removed(account: &str) {
    if !super::on() || account.is_empty() { return; }
    let account = account.to_string();
    thread::spawn(move || if let Err(e) = end(&account) { eprintln!("[openmausbot] a removed account: {e}"); });
}
fn end(account: &str) -> Result {
    let Some(id) = find(&talk::ask("GET", "/api/instances", None)?, &called(account)) else { return Ok(()) };
    let _ = fs::remove_file(folder(&id).join(TOKEN));
    // (a Bot that is still set to it keeps it from being deleted. Then what runs on it ends, and it has no sign-in)
    let gone = || talk::ask("DELETE", &format!("/api/instances/{id}"), None).or_else(|_| talk::ask("PATCH", &format!("/api/instances/{id}"), Some(json!({"displayName": format!("removed {}", &paths::random_hex(1)[..8])}))));
    for _ in 0..10 { if gone().is_ok() { return Ok(()); } sleep(secs(3)); }
    gone().map(|_| ())
}
