//! What a Bot may sign in with that lies elsewhere: the user's 1Password or Bitwarden, and the mailbox that codes come to.
//!
//! Each is read with its maker's own program, which fridae fetches when the user links it, always the same version by its hash.
//! What is kept here is the key to it, in a file only this user can read, and in memory the names of the logins, never a
//! password: that is read at the moment it is typed.
use super::browser::{belongs, host_of};
use super::mail::Mailbox;
use serde::{Deserialize, Serialize};
use crate::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Kind { OnePassword, Bitwarden }
use Kind::*;
impl Kind {
    pub(super) fn name(self) -> &'static str { match self { OnePassword => "1Password", Bitwarden => "Bitwarden" } }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Keys {
    /// a service account's
    onepassword: String,
    bitwarden: Option<Warden>,
    mailbox: Option<Mailbox>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Warden { server: String, client_id: String, client_secret: String, password: String }

fn file() -> PathBuf { paths::private_dir().join("vaults.json") }
static KEYS: Mutex<Option<Keys>> = Mutex::new(None);
fn keys() -> Keys { lock(&KEYS).get_or_insert_with(|| fs::read_to_string(file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()).clone() }
fn keep(f: impl FnOnce(&mut Keys)) -> Result {
    let mut k = keys();
    f(&mut k);
    crate::task_queue::write_private_json_700(&file(), &k)?;
    *lock(&KEYS) = Some(k);
    Ok(())
}

/// The mailbox codes come to: the one linked here, or the Gmail that the user connected as an app.
pub(super) fn mailbox() -> Option<Mailbox> {
    keys().mailbox.or_else(|| crate::server_hooks::with_store(|s| s.gmail_login()).map(|(address, password)| Mailbox { address, password, host: String::new() }))
}

// ----------------------------------------------------------------------------------------------------- their programs

/// (its file here, where it comes from, the hash of that, its name inside)
fn source(kind: Kind) -> Option<(&'static str, &'static str, &'static str, &'static str)> {
    match (kind, env::consts::OS, env::consts::ARCH) {
        (OnePassword, "linux", "x86_64") => Some(("op-2.44.0", "https://cache.agilebits.com/dist/1P/op2/pkg/v2.44.0/op_linux_amd64_v2.44.0.zip", "1a4ee124f17d306bb280916be7cb51b0ff897944f776f2110d2d19b05b54824c", "op")),
        (OnePassword, "linux", "aarch64") => Some(("op-2.44.0", "https://cache.agilebits.com/dist/1P/op2/pkg/v2.44.0/op_linux_arm64_v2.44.0.zip", "8f16080e2a947bdc41b50c1169eb02c1b8a2aacda5a326ffbc67cc3833182c4a", "op")),
        (Bitwarden, "linux", "x86_64") => Some(("bw-2026.11.2", "https://github.com/bitwarden/clients/releases/download/cli-v2026.11.2/bw-oss-linux-2026.11.2.zip", "c03ed7f6612a39e9850b53db9154358e301679a162b06f31acd428be3fa6bd88", "bw")),
        (Bitwarden, "linux", "aarch64") => Some(("bw-2026.11.2", "https://github.com/bitwarden/clients/releases/download/cli-v2026.11.2/bw-oss-linux-arm64-2026.11.2.zip", "77edb199cba34305152e1d145704d44d64e175870c67872a054ab4e041e48ebb", "bw")),
        _ => None,
    }
}
fn shed() -> PathBuf { paths::private_dir().join("vault-tools") }

/// Its program, fetched the first time.
fn program(kind: Kind) -> Result<PathBuf> {
    static ONE: Mutex<()> = Mutex::new(());
    #[cfg(test)]
    if let Some(p) = lock(&tests::FAKE).clone() { return Ok(p); }
    let (file, from, sha, inside) = source(kind).ok_or("Password managers can be linked on a headless Linux server.")?;
    let _one = lock(&ONE);
    let to = shed().join(file);
    if to.is_file() { return Ok(to); }
    let away = |_| format!("{}'s own program couldn't be fetched. Try again in a moment.", kind.name());
    fs::create_dir_all(shed()).map_err(|e| format!("Its program couldn't be kept: {e}"))?;
    let web: ureq::Agent = rc::http_client(300).build().into();
    let raw = web.get(from).call().map_err(|_| away(()))?.body_mut().with_config().limit(200_000_000).read_to_vec().map_err(|_| away(()))?;
    use sha2::Digest;
    if paths::hex(&sha2::Sha256::digest(&raw)) != sha { bail!("What came for {}'s program isn't what was expected, so it wasn't used.", kind.name()); }
    let mut zip = zip::ZipArchive::new(io::Cursor::new(raw)).map_err(|_| away(()))?;
    let part = shed().join(format!("{file}.part"));
    let mut out = fs::File::create(&part).map_err(|e| format!("Its program couldn't be kept: {e}"))?;
    io::copy(&mut zip.by_name(inside).map_err(|_| away(()))?, &mut out).map_err(|e| format!("Its program couldn't be kept: {e}"))?;
    drop(out);
    #[cfg(unix)]
    { use std::os::unix::fs::PermissionsExt; fs::set_permissions(&part, fs::Permissions::from_mode(0o700)).str_err()?; }
    fs::rename(&part, &to).str_err()?;
    Ok(to)
}

/// Runs it with nothing of the server's own surroundings. A key goes in by the environment, never as an argument.
fn run(kind: Kind, args: &[&str], env: &[(&str, &str)]) -> Result<String> {
    let home = shed().join(match kind { OnePassword => "op-home", Bitwarden => "bw-home" });
    let _ = fs::create_dir_all(&home);
    let mut cmd = Command::new(program(kind)?);
    cmd.args(args).env_clear().env("PATH", "/usr/bin:/bin").env("HOME", &home).env("BITWARDENCLI_APPDATA_DIR", &home).env("BW_NOINTERACTION", "true").env("OP_CACHE", "false").envs(env.iter().copied()).current_dir(&home);
    match crate::signin::run_fed(cmd, secs(60), None, "vault", &|| false) {
        Some((out, _, true)) => Ok(out),
        Some((_, err, false)) => Err(clamp_chars(err.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("It said no."), 240)),
        None => Err(format!("{} didn't answer in time.", kind.name())),
    }
}
fn read(kind: Kind, args: &[&str], env: &[(&str, &str)]) -> Result<Value> { serde_json::from_str(run(kind, args, env)?.trim()).map_err(|_| format!("{}'s answer couldn't be read.", kind.name())) }

// -------------------------------------------------------------------------------------------------------- Bitwarden

/// The key to the open vault, for as long as fridae runs.
static OPEN: Mutex<Option<String>> = Mutex::new(None);

fn unlock(w: &Warden) -> Result<String> {
    let mut open = lock(&OPEN);
    if let Some(s) = &*open { return Ok(s.clone()); }
    let env = [("BW_CLIENTID", w.client_id.as_str()), ("BW_CLIENTSECRET", &w.client_secret), ("FRIDAE_BW", &w.password)];
    let state = || read(Bitwarden, &["status"], &[]).unwrap_or_default();
    let server = if w.server.is_empty() { "https://vault.bitwarden.com" } else { &w.server };
    let now = state();
    if now.text("status") != "unauthenticated" && now.str("serverUrl").unwrap_or("https://vault.bitwarden.com").trim_end_matches('/') != server.trim_end_matches('/') { clear(); }
    if state().text("status") == "unauthenticated" {
        run(Bitwarden, &["config", "server", server], &[])?;
        run(Bitwarden, &["login", "--apikey"], &env).map_err(|e| format!("Bitwarden didn't accept that API key: {e}"))?;
    }
    let key = run(Bitwarden, &["unlock", "--passwordenv", "FRIDAE_BW", "--raw"], &env).map_err(|_| "Bitwarden didn't accept the master password.")?.trim().to_string();
    if key.is_empty() { bail!("Bitwarden didn't open the vault."); }
    *open = Some(key.clone());
    Ok(key)
}

// ------------------------------------------------------------------------------------------------------- their logins

/// A login there, by what may be known of it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Linked { pub kind: Kind, pub id: String, vault: String, pub title: String, pub username: String, /** the pages it was saved for */ pub pages: Vec<String> }

#[derive(Default)]
struct List { all: Vec<Linked>, at: Option<Instant>, error: String, busy: bool }
static LISTS: Mutex<Option<HashMap<Kind, List>>> = Mutex::new(None);
/// A list is as good as new for this long. After it, it is read again beside what goes on.
const FRESH: Duration = secs(300);

fn page_of(s: &str) -> Option<String> {
    let s = s.trim();
    let s = if s.contains("://") { s.to_string() } else { format!("https://{s}") };
    (!host_of(&s).is_empty()).then_some(s)
}

fn list(kind: Kind, k: &Keys) -> Result<Vec<Linked>> {
    match kind {
        OnePassword => {
            let all = read(kind, &["item", "list", "--categories", "Login", "--format", "json"], &[("OP_SERVICE_ACCOUNT_TOKEN", &k.onepassword)])?;
            Ok(all.as_array().into_iter().flatten().map(|i| Linked { kind, id: i.text("id").into(), vault: i["vault"].text("id").into(), title: i.text("title").into(), username: i.text("additional_information").into(),
                pages: i["urls"].as_array().into_iter().flatten().filter_map(|u| page_of(u.text("href"))).collect() }).collect())
        }
        Bitwarden => {
            let w = k.bitwarden.as_ref().ok_or("Bitwarden isn't linked.")?;
            let mut last = String::new();
            // (a session ends when the program is updated or its folder cleaned: then it is opened anew, once)
            for _ in 0..2 {
                let key = unlock(w)?;
                let env = [("BW_SESSION", key.as_str())];
                match run(kind, &["sync"], &env).and_then(|_| read(kind, &["list", "items"], &env)) {
                    // (a rule by pattern, 4, and one that says never, 5, name no page)
                    Ok(all) => return Ok(all.as_array().into_iter().flatten().filter(|i| i["type"] == 1).map(|i| Linked { kind, id: i.text("id").into(), vault: String::new(), title: i.text("name").into(), username: i["login"].text("username").into(),
                        pages: i["login"]["uris"].as_array().into_iter().flatten().filter(|u| !matches!(u["match"].as_u64(), Some(4 | 5))).filter_map(|u| page_of(u.text("uri"))).collect() }).collect()),
                    Err(e) => { last = e; *lock(&OPEN) = None; }
                }
            }
            Err(last)
        }
    }
}

fn linked(k: &Keys) -> Vec<Kind> { [(OnePassword, !k.onepassword.is_empty()), (Bitwarden, k.bitwarden.is_some())].into_iter().filter(|x| x.1).map(|x| x.0).collect() }

/// Reads the list again and keeps it, or what went wrong.
fn refresh(kind: Kind) -> Result {
    { let mut l = lock(&LISTS); let l = l.get_or_insert_with(HashMap::new).entry(kind).or_default(); if l.busy { return Ok(()); } l.busy = true; }
    let got = list(kind, &keys());
    let mut l = lock(&LISTS);
    let l = l.get_or_insert_with(HashMap::new).entry(kind).or_default();
    (l.busy, l.at) = (false, Some(Instant::now()));
    match got { Ok(all) => { (l.all, l.error) = (all, String::new()); Ok(()) } Err(e) => { l.error = e.clone(); Err(e) } }
}

/// The logins there. A list that was never read is waited for, and one that is old is read again beside what goes on.
pub(super) fn logins() -> Vec<Linked> {
    let kinds = linked(&keys());
    let first = |k: &Kind| lock(&LISTS).as_ref().and_then(|l| l.get(k)).is_none_or(|l| l.at.is_none());
    thread::scope(|s| for k in kinds.iter().copied().filter(first) { s.spawn(move || refresh(k)); });
    // (somebody else is reading it for the first time)
    let end = Instant::now() + secs(30);
    while kinds.iter().any(first) && Instant::now() < end { sleep(millis(100)); }
    let l = lock(&LISTS);
    let Some(l) = l.as_ref() else { return Vec::new() };
    kinds.iter().filter_map(|k| l.get(k).map(|l| (*k, l))).flat_map(|(k, l)| {
        if !l.busy && l.at.is_some_and(|t| t.elapsed() > FRESH) { thread::spawn(move || refresh(k)); }
        l.all.clone()
    }).collect()
}
/// At the start of a server: what is linked is known before the first Bot asks.
pub(super) fn start_up() { let _ = logins(); }
/// Reads every list once more, now: a page wants a login and none is known. One that was only just read is left.
pub(super) fn look_again() {
    let due: Vec<Kind> = linked(&keys()).into_iter().filter(|k| lock(&LISTS).as_ref().and_then(|l| l.get(k)).and_then(|l| l.at).is_none_or(|t| t.elapsed() > secs(20))).collect();
    thread::scope(|s| for kind in due { s.spawn(move || refresh(kind)); });
}

impl Linked {
    /// The page of it that fits where the browser is, else its first.
    pub(super) fn page_for(&self, url: &str) -> Option<&String> { self.pages.iter().find(|p| belongs(url, &host_of(p))).or(self.pages.first()) }

    /// Its password and the key its codes are made from, read now.
    pub(super) fn secrets(&self) -> Result<(String, String)> {
        let k = keys();
        let gone = || format!("That login is no longer in {}, or has no password there.", self.kind.name());
        let (password, totp) = match self.kind {
            OnePassword => {
                let i = read(self.kind, &["item", "get", &self.id, "--vault", &self.vault, "--format", "json", "--reveal"], &[("OP_SERVICE_ACCOUNT_TOKEN", &k.onepassword)])?;
                let field = |fits: &dyn Fn(&Value) -> bool| i["fields"].as_array().into_iter().flatten().find(|f| fits(f)).map(|f| f.text("value").to_string()).unwrap_or_default();
                (field(&|f| f["purpose"] == "PASSWORD" || f["id"] == "password"), field(&|f| f["type"] == "OTP"))
            }
            Bitwarden => {
                let key = unlock(k.bitwarden.as_ref().ok_or_else(gone)?)?;
                let i = read(self.kind, &["get", "item", &self.id], &[("BW_SESSION", &key)])?;
                (i["login"].text("password").to_string(), i["login"].text("totp").to_string())
            }
        };
        if password.is_empty() { return Err(gone()); }
        Ok((password, totp))
    }
}

// ----------------------------------------------------------------------------------------------------------- the page

/// GET /api/vaults: what is linked, by name and number. No key ever comes back.
pub(crate) fn api_get() -> Value {
    let k = keys();
    let one = |kind: Kind| {
        let l = lock(&LISTS);
        let l = l.as_ref().and_then(|l| l.get(&kind));
        json!({"linked": linked(&k).contains(&kind), "logins": l.map(|l| l.all.iter().filter(|i| !i.pages.is_empty()).count()), "error": l.map(|l| l.error.as_str()).unwrap_or(""), "reading": l.is_none_or(|l| l.at.is_none())})
    };
    let gmail = k.mailbox.is_none().then(mailbox).flatten();
    json!({"ok": true, "able": source(OnePassword).is_some() && super::server(), "onepassword": one(OnePassword), "bitwarden": one(Bitwarden),
        "mailbox": {"linked": k.mailbox.is_some() || gmail.is_some(), "address": k.mailbox.as_ref().or(gmail.as_ref()).map(|m| m.address.as_str()).unwrap_or(""), "app": gmail.is_some()}})
}

/// POST /api/vaults {action: link | unlink | refresh, kind, …}. A key that doesn't open anything is not kept.
pub(crate) fn api_post(body: &Value) -> Value {
    match post(body) { Ok(()) => { crate::server_hooks::notify_changed(); api_get() } Err(e) => err_json(e) }
}
fn post(body: &Value) -> Result {
    if !super::server() { bail!("Password managers can be linked on a headless Linux server, where the Bots have their computers."); }
    let word = |k: &str| body.text(k).trim().to_string();
    let forget = |kind: Kind| { if let Some(l) = lock(&LISTS).as_mut() { l.remove(&kind); } };
    match (body.text("action"), body.text("kind")) {
        ("link", "onepassword") => {
            let token = word("token");
            if !token.starts_with("ops_") { bail!("That isn't a service account's token: those start with ops_. Make one at 1password.com, under Developer, Service Accounts."); }
            let had = keys().onepassword;
            forget(OnePassword);
            keep(|k| k.onepassword = token)?;
            refresh(OnePassword).map_err(|e| { let _ = keep(|k| k.onepassword = had.clone()); forget(OnePassword); format!("1Password didn't accept that token: {e}") })
        }
        ("link", "bitwarden") => {
            let w = Warden { server: word("server"), client_id: word("client_id"), client_secret: word("client_secret"), password: body.text("password").to_string() };
            if !w.client_id.starts_with("user.") || w.client_secret.is_empty() || w.password.is_empty() { bail!("Fill in your personal API key's client_id, which starts with user., its client_secret, and your master password."); }
            if !w.server.is_empty() && host_of(&w.server).is_empty() { bail!("The server's address starts with https://."); }
            let had = keys().bitwarden;
            shut();
            keep(|k| k.bitwarden = Some(w))?;
            refresh(Bitwarden).inspect_err(|_| { shut(); let _ = keep(|k| k.bitwarden = had.clone()); })
        }
        ("link", "mailbox") => {
            let m = Mailbox { address: word("address"), password: body.text("password").to_string(), host: word("host") };
            if !m.address.contains('@') || m.password.is_empty() { bail!("Fill in the address and its app password."); }
            m.check()?;
            keep(|k| k.mailbox = Some(m))
        }
        ("unlink", "onepassword") => { forget(OnePassword); keep(|k| k.onepassword.clear()) }
        ("unlink", "bitwarden") => { shut(); keep(|k| k.bitwarden = None) }
        ("unlink", "mailbox") => keep(|k| k.mailbox = None),
        ("refresh", "onepassword") => refresh(OnePassword),
        ("refresh", "bitwarden") => refresh(Bitwarden),
        _ => bail!("Unknown action."),
    }
}
/// Nothing of the vault is left on the disk, the session to it included.
fn clear() { let _ = fs::remove_dir_all(shed().join("bw-home")); }
fn shut() {
    *lock(&OPEN) = None;
    if let Some(l) = lock(&LISTS).as_mut() { l.remove(&Bitwarden); }
    clear();
}

#[cfg(test)]
#[path = "vaults_tests.rs"]
pub(super) mod tests;
