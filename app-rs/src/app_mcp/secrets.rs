//! What the user gave a chat on a private card (`tools::secret`): each value is in a file of its own that only this user can
//! read, in a folder with a name nobody can guess, and it goes when the chat ends or a day later. The chat's AI is told the
//! path and never the value.
//!
//! The folder can't be one of `paths::app_secrets()`: those are refused to every AI, and here one has to read its own. What
//! keeps the others out is the name. The folder above can be passed through but not listed, and neither a value nor a
//! folder's name is ever in what the app keeps or shows of a chat (`raws`, `hide`), whatever an AI prints. An AI has the
//! user's own rights in its shell all the same, so this is no wall between two of them.

use serde::{Deserialize, Serialize};

use crate::prelude::*;
use super::keys::REDACTED;

/// The list of what is kept, without a value in it.
pub const FILE: &str = "chat-secrets.json";
/// A value is gone this long after the user gave it, whatever became of the chat. (Seconds.)
pub const KEEP: f64 = 24.0 * 3600.0;
/// How many texts are still kept out of the chats once their files are gone.
const HIDDEN_MOST: usize = 2000;

/// One value: what it is called on the card, and its file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Named { pub label: String, pub file: String, /// no secret itself, as a user name
    pub plain: bool }

/// What one card brought.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept { pub chat: String, pub dir: String, pub until: f64, pub files: Vec<Named>, /// what tells the card from others
    pub about: String, /// what the AI said it was for
    pub reason: String }

/// What the user typed in one field. (No Debug: it would show the value.)
pub struct Given { pub label: String, pub value: String, pub plain: bool }

impl Kept {
    fn folder(&self) -> PathBuf { folder().join(&self.dir) }
    /// Each value's name and the file it is in.
    pub fn paths(&self) -> Vec<(String, PathBuf)> { self.files.iter().map(|f| (f.label.clone(), self.folder().join(&f.file))).collect() }
}

/// A text that stays out of the chats: everywhere, or (a word anyone may write, a short number) only in the chat it was given to.
struct Hidden { chat: String, text: String, anywhere: bool }

static STORE: Mutex<Option<Vec<Kept>>> = Mutex::new(None);
static HIDDEN: RwLock<Vec<Hidden>> = RwLock::new(Vec::new());

/// Beside the added accounts: on this computer only, in no folder that is synced or that an AI works in.
pub fn folder() -> PathBuf { crate::accounts::base().with_file_name("chat-secrets") }
pub fn file() -> PathBuf { paths::private_dir().join(FILE) }

fn with<R>(f: impl FnOnce(&mut Vec<Kept>) -> R) -> R {
    let mut all = lock(&STORE);
    f(all.get_or_insert_with(|| {
        let list: Vec<Kept> = fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        // (a name from the file becomes a path that is deleted)
        let list: Vec<Kept> = list.into_iter().filter(|k| !k.dir.is_empty() && k.dir.chars().all(|c| c.is_ascii_hexdigit())).collect();
        for k in &list {
            hide_from_now(k, &k.paths().iter().map(|(_, p)| fs::read_to_string(p).unwrap_or_default()).collect::<Vec<_>>());
        }
        list
    }))
}
fn save(list: &[Kept]) -> Result { crate::task_queue::write_private_json_700(&file(), &list) }

/// Puts the values away for the chat.
pub fn keep(chat: &str, about: &str, reason: &str, values: &[Given]) -> Result<Kept> {
    let mut files: Vec<Named> = Vec::new();
    for v in values {
        let name = file_name(&v.label);
        let taken = files.iter().any(|f| f.file == name);
        files.push(Named { label: v.label.clone(), file: if taken { format!("{name}-{}", files.len() + 1) } else { name }, plain: v.plain });
    }
    let kept = Kept { chat: chat.into(), dir: rc::random_hex(16), until: paths::now_secs() + KEEP, files, about: about.into(), reason: reason.into() };
    let texts: Vec<String> = values.iter().map(|v| in_file(&v.value)).collect();
    hide_from_now(&kept, &texts);
    // (listed before it is written: whatever happens in between, it is known and goes)
    with(|all| { all.push(kept.clone()); save(all).inspect_err(|_| { all.pop(); }) }).context("Could not save it")?;
    let write = || -> io::Result<()> {
        let base = folder();
        fs::create_dir_all(&base)?;
        // passed through, not listed: a search through the user's files does not come by here
        paths::set_mode(&base, 0o300);
        fs::create_dir(kept.folder())?;
        paths::set_mode(&kept.folder(), 0o700);
        for ((_, path), text) in kept.paths().iter().zip(&texts) { crate::remote_common::write_private(path, text.as_bytes())?; }
        Ok(())
    };
    if let Err(e) = write() { discard(&kept.dir); return Err(format!("Could not save it: {e}")); }
    Ok(kept)
}

/// What the chat was given on such a card, while it is still there.
pub fn given(chat: &str, about: &str) -> Option<Kept> {
    let now = paths::now_secs();
    with(|all| all.iter().rev().find(|k| k.chat == chat && k.until > now && k.about == about).cloned()).filter(|k| k.paths().iter().all(|(_, p)| p.is_file()))
}

/// Everything of a chat that ended goes.
pub fn end(chat: &str) { drop_those(|k| k.chat == chat); }
/// One card's values go: the AI is no longer there to use them, or asked anew.
pub fn discard(dir: &str) { drop_those(|k| k.dir == dir); }
/// What is past its time goes.
pub fn sweep() { let now = paths::now_secs(); drop_those(|k| k.until <= now); }

fn drop_those(over: impl Fn(&Kept) -> bool) {
    with(|all| {
        let was = all.clone();
        for k in all.iter_mut().filter(|k| over(k)) { k.until = 0.0; }
        // (one that could not be deleted, as when a program on Windows has it open, stays on the list and is tried again)
        all.retain(|k| k.until > 0.0 || !gone(&k.folder()));
        if *all != was && let Err(e) = save(all) { eprintln!("[secrets] could not save the list: {e}"); }
        if all.is_empty() && !was.is_empty() { let _ = fs::remove_dir(folder()); }
    });
}
fn gone(dir: &Path) -> bool { match fs::remove_dir_all(dir) { Ok(()) => true, Err(e) => e.kind() == io::ErrorKind::NotFound } }

/// At launch, before a chat says anything: what is past its time goes, and the values that stay are kept out of the chats again.
pub fn start_up() {
    sweep();
    thread::spawn(|| loop { sleep(secs(600)); sweep(); });
}

/// As it stands in the file: a line as it is, without what a copied one brings along at its ends; a key of several lines ends
/// with a line break, or programs refuse it.
fn in_file(value: &str) -> String {
    let v = value.trim().replace("\r\n", "\n");
    if v.contains('\n') { v + "\n" } else { v }
}

fn file_name(label: &str) -> String {
    let plain: String = label.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let name = plain.split('-').nonempty().joined("-");
    let name = clamp_chars(&name, 40).trim_end_matches('-').to_string();
    if name.is_empty() { "secret".into() } else { name }
}

// --------------------------------------------------------------------------------- kept out of what the chats show

/// What a key is made of, in one piece.
fn runs(t: &str) -> impl Iterator<Item = &str> { t.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=' | '_' | '-'))) }
fn mixed(t: &str) -> bool { t.chars().any(|c| c.is_ascii_digit()) && t.chars().any(char::is_alphabetic) }

/// Whether it stands for nothing else, so that no chat need ever show it. A plain word, a region ("us-east-1"), a mail address
/// or a page's stands in other chats too, and is hidden only where it was given.
fn telling(t: &str) -> bool {
    let (upper, lower, digit) = (t.chars().any(char::is_uppercase), t.chars().any(char::is_lowercase), t.chars().any(|c| c.is_ascii_digit()));
    if let Some((_, rest)) = t.split_once("://") {
        // (one with a password in it, or with a long key: a webhook's address is a key itself)
        return rest.split(['/', '?', '#']).next().is_some_and(|host| host.contains('@')) || rest.split(|c: char| !c.is_ascii_alphanumeric()).any(|p| p.len() >= 16 && mixed(p));
    }
    if t.split_once('@').is_some_and(|(name, host)| host.contains('.') && (name.to_owned() + host).chars().all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))) { return false; }
    (t.len() >= 8 && upper && lower && digit)
        || t.split(|c: char| !c.is_alphanumeric()).any(|p| p.len() >= 12 && mixed(p))
        || (t.len() >= 16 && (t.chars().all(char::is_alphabetic) || t.split_whitespace().count() > 2 || runs(t).any(|p| p.len() >= 24 && mixed(p))))
        || (t.len() >= 12 && digit && t.chars().any(|c| !c.is_alphanumeric() && !matches!(c, '-' | '_' | '.' | '/' | ':' | ' ')))
}

fn hide_from_now(k: &Kept, values: &[String]) {
    let mut texts: Vec<(String, bool)> = vec![(k.dir.clone(), true)];
    // (a user name may be part of every path the chat shows)
    let home = paths::home_dir().shown();
    let mut add = |t: &str, anywhere: bool| if t.len() >= 4 && (anywhere || !home.contains(t)) && !texts.iter().any(|(x, _)| x == t) { texts.push((t.to_string(), anywhere)); };
    for (_, v) in k.files.iter().zip(values).filter(|(f, _)| !f.plain) {
        let whole = v.trim();
        let several = whole.contains('\n');
        add(whole, several || telling(whole));
        // a program may print it as JSON has it, and a key file line by line or only the key in it
        let quoted = json!(whole).to_string();
        add(&quoted[1..quoted.len() - 1], several || telling(whole));
        let loose = whole.replace("\\n", "\n");
        for r in runs(&loose).filter(|r| r.len() >= 20 && mixed(r)) { add(r, true); }
    }
    let mut all = write_lock(&HIDDEN);
    all.extend(texts.into_iter().map(|(text, anywhere)| Hidden { chat: k.chat.clone(), text, anywhere }));
    let over = all.len().saturating_sub(HIDDEN_MOST);
    all.drain(..over);
}

/// The texts that no chat shows, the longest first (one may be part of another): they go the way of the toolbox's own keys.
pub fn raws() -> Vec<String> {
    let mut out: Vec<String> = read_lock(&HIDDEN).iter().filter(|h| h.anywhere).map(|h| h.text.clone()).collect();
    out.sort_by_key(|t| std::cmp::Reverse(t.len()));
    out
}

/// And those that only the chat they were given to does not show, nor a helper of it (`parent`).
pub fn hide(chat: &str, parent: Option<&str>, v: &mut Value) {
    let mine: Vec<String> = read_lock(&HIDDEN).iter().filter(|h| !h.anywhere && (h.chat == chat || Some(h.chat.as_str()) == parent)).map(|h| h.text.clone()).collect();
    if !mine.is_empty() { super::keys::redact_value_with(&mine, v); }
}

/// How many bytes at the end of a reply that is still being written may be the start of a value: they wait for what follows.
pub fn begun(chat: &str, text: &str) -> usize {
    let all = read_lock(&HIDDEN);
    let of_it: Vec<&str> = all.iter().filter(|h| h.anywhere || h.chat == chat).map(|h| h.text.as_str()).collect();
    let at = text.len() - of_it.iter().map(|t| {
        let most = t.len().saturating_sub(1).min(text.len());
        (1..=most).rev().find(|&n| t.is_char_boundary(n) && text.ends_with(&t[..n])).unwrap_or(0)
    }).max().unwrap_or(0);
    // (never through a whole one, whose last letter may be another's first: that one waits as well)
    text.len() - around(&of_it, text, at).0
}

/// Where a text may be cut near `at`, before or after it: not through a value, since half of one is not known for what it is.
pub fn cuts(text: &str, at: usize) -> (usize, usize) {
    let all = read_lock(&HIDDEN);
    around(&all.iter().map(|h| h.text.as_str()).collect::<Vec<_>>(), text, at)
}
fn around(hidden: &[&str], text: &str, at: usize) -> (usize, usize) {
    let (mut from, mut to) = (at, at);
    let spans: Vec<(usize, usize)> = hidden.iter().flat_map(|t| text.match_indices(*t).map(|(i, m)| (i, i + m.len()))).collect();
    while let Some(&(i, _)) = spans.iter().find(|&&(i, end)| i < from && from < end) { from = i; }
    while let Some(&(_, end)) = spans.iter().find(|&&(i, end)| i < to && to < end) { to = end; }
    (from, to)
}

/// A text without the values, for a place that shortens it or masks parts of it before a chat has it.
pub fn clean(text: &str) -> String {
    let mut v = json!(text);
    super::keys::global().redact_value(&mut v);
    v.as_str().unwrap_or_default().to_string()
}

#[cfg(test)]
pub(crate) fn forget_for_test() { *lock(&STORE) = None; write_lock(&HIDDEN).clear(); }
#[cfg(test)]
pub(crate) fn age_for_test(chat: &str, until: f64) { with(|all| for k in all.iter_mut().filter(|k| k.chat == chat) { k.until = until; }) }

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The list is one for the whole program: its tests take turns.
    pub(crate) static ONE: Mutex<()> = Mutex::new(());

    fn put(chat: &str, values: &[(&str, &str)]) -> Kept {
        keep(chat, values[0].0, "To test.", &values.iter().map(|(l, v)| Given { label: l.to_string(), value: v.to_string(), plain: l.starts_with("Plain") }).collect::<Vec<_>>()).unwrap()
    }
    fn one(chat: &str, value: &str) -> (Kept, PathBuf) {
        let k = put(chat, &[("Stripe secret key", value)]);
        let p = k.paths()[0].1.clone();
        (k, p)
    }

    #[test]
    fn a_value_is_in_a_file_of_its_own_until_the_chat_ends() {
        let _s = lock(&ONE);
        let (k, p) = one("sec-a", "  sk_live_AbC123xyz\n");
        assert_eq!(fs::read_to_string(&p).unwrap(), "sk_live_AbC123xyz", "without what copying brings along");
        assert_eq!((p.file_name().unwrap().to_str(), k.dir.len()), (Some("stripe-secret-key"), 32));
        assert!(!paths::app_secrets().iter().any(|s| p.starts_with(s)), "its own AI must be able to read it");
        assert!(paths::app_secrets().iter().any(|s| file().starts_with(s)), "the list is nobody's");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!((mode(&p), mode(p.parent().unwrap()), mode(&folder())), (0o600, 0o700, 0o300));
        }
        let list = fs::read_to_string(file()).unwrap();
        assert!(list.contains(&k.dir) && !list.contains("sk_live"), "{list}");
        assert_eq!(given("sec-a", "Stripe secret key"), Some(k));
        assert_eq!((given("sec-b", "Stripe secret key"), given("sec-a", "Other")), (None, None));
        let (_, other) = one("sec-b", "another-Value-1");
        end("sec-a");
        assert!(!p.parent().unwrap().exists() && other.exists() && given("sec-a", "Stripe secret key").is_none());
        end("sec-b");
        assert!(!other.exists());
    }

    #[test]
    fn several_values_and_keys_of_several_lines() {
        let _s = lock(&ONE);
        let k = put("sec-many", &[("User", "river"), ("user!", "x1"), ("Schlüssel", "-----BEGIN KEY-----\r\nMIIEvQIBADANBgkqhkiG9w0\r\n-----END KEY-----"), ("…", "y")]);
        let p = k.paths();
        assert_eq!(p.iter().map(|(_, p)| p.file_name().unwrap().to_str().unwrap()).collect::<Vec<_>>(), ["user", "user-2", "schl-ssel", "secret"]);
        assert_eq!(fs::read_to_string(&p[2].1).unwrap(), "-----BEGIN KEY-----\nMIIEvQIBADANBgkqhkiG9w0\n-----END KEY-----\n");
        assert!(raws().contains(&"MIIEvQIBADANBgkqhkiG9w0".to_string()) && !raws().contains(&"-----BEGIN KEY-----".to_string()));
        end("sec-many");
    }

    #[test]
    fn it_goes_after_a_day_and_is_found_again_after_a_restart() {
        let _s = lock(&ONE);
        let (k, p) = one("sec-late", "tok-Restart-77");
        assert!((k.until - paths::now_secs() - KEEP).abs() < 5.0);
        forget_for_test();
        assert!(!raws().contains(&"tok-Restart-77".to_string()));
        sweep();
        assert!(p.exists() && raws().contains(&"tok-Restart-77".to_string()) && raws().contains(&k.dir), "kept, and still kept out of the chats");
        age_for_test("sec-late", paths::now_secs() - 1.0);
        assert!(given("sec-late", "Stripe secret key").is_none());
        sweep();
        assert!(!p.exists() && !fs::read_to_string(file()).unwrap().contains(&k.dir));
        assert!(raws().contains(&"tok-Restart-77".to_string()), "an AI may still have it in its head");
    }

    #[test]
    fn a_folder_name_in_the_list_can_only_be_one_of_ours() {
        let _s = lock(&ONE);
        let there = paths::test_dir("not-a-secret");
        fs::create_dir_all(&there).unwrap();
        save(&[Kept { chat: "x".into(), dir: "../not-a-secret".into(), ..Default::default() }, Kept::default()]).unwrap();
        forget_for_test();
        sweep();
        assert!(there.is_dir() && with(|all| all.is_empty()));
    }

    #[test]
    fn no_chat_shows_a_value_and_a_plain_word_only_its_own_hides() {
        let _s = lock(&ONE);
        forget_for_test();
        let (k, p) = one("sec-hide", "sk_Live_\"Q\"9");
        put("sec-hide", &[("Database password", "postgres"), ("Plain region", "us-west-2")]);
        let shown = |chat: &str, t: &str| { let mut v = json!({"text": t}); super::super::keys::global().redact_value(&mut v); hide(chat, None, &mut v); v.text("text").to_string() };
        assert_eq!(shown("elsewhere", "key sk_Live_\"Q\"9."), format!("key {REDACTED}."));
        assert_eq!(shown("elsewhere", r#"{"k":"sk_Live_\"Q\"9"}"#), format!(r#"{{"k":"{REDACTED}"}}"#), "as JSON has it");
        assert!(!shown("elsewhere", &p.shown()).contains(&k.dir), "the folder's name is what opens it");
        assert_eq!((shown("sec-hide", "PG=postgres").as_str(), shown("elsewhere", "Install postgres").as_str()), ("PG=[redacted]", "Install postgres"));
        assert_eq!((begun("sec-hide", "It is sk_Li"), begun("elsewhere", "It is sk_Li"), begun("elsewhere", "It is post"), begun("sec-hide", "It is post"), begun("sec-hide", "It is p"), begun("sec-hide", "It is")), (5, 5, 0, 4, 1, 1));
        // one that ends as it begins, or as another does, is not cut in two
        put("sec-hide", &[("a", "Zx9-1234Z"), ("b", "4Zy-5678901234567")]);
        assert_eq!((begun("sec-hide", "Is Zx9-1234Z"), begun("sec-hide", "Is Zx9-1234Z."), begun("sec-hide", "Is Zx9-1234Zx")), (9, 0, 10));
        // nor is one cut through where a text is shortened, also a word that only its own chat hides
        let long = "x Zx9-1234Z postgres y";
        assert_eq!((cuts(long, 5), cuts(long, 15), cuts(long, 1), cuts(long, long.len())), ((2, 11), (12, 20), (1, 1), (long.len(), long.len())));
        // what is no secret stays readable, and a helper of the chat hides what the chat does
        assert_eq!(shown("sec-hide", "in us-west-2"), "in us-west-2");
        let mut v = json!({"text": "PG=postgres"});
        hide("its-helper", Some("sec-hide"), &mut v);
        assert_eq!(v["text"], "PG=[redacted]");
        end("sec-hide");
        // a key in a file of its own form: the key is hidden, the lines that every such file has are not
        let json = r#"{"type": "service_account", "private_key": "-----BEGIN PRIVATE KEY-----\nMIIEvAIBADANBgkqhkiG9w0BAQEF77\n-----END PRIVATE KEY-----\n", "token_uri": "https://oauth2.googleapis.com/token"}"#;
        put("sec-hide", &[("Account file", &(json.replace(", ", ",\n")))]);
        assert_eq!(shown("elsewhere", "MIIEvAIBADANBgkqhkiG9w0BAQEF77"), REDACTED);
        assert_eq!(shown("elsewhere", r#""token_uri": "https://oauth2.googleapis.com/token""#), r#""token_uri": "https://oauth2.googleapis.com/token""#);
        end("sec-hide");
    }

    #[test]
    fn what_stands_for_nothing_else() {
        for t in ["tok-Restart-77", "ghp_16C7e42F292c6912E7", "0123456789abcdef", "correct horse battery staple", "onlylettersbutlong", "p4ss!word-long", "postgres://app:pw@db.example.com/x", "https://hooks.slack.com/services/T0/B0/a1B2c3D4e5F6g7H8", "AKIAIOSFODNN7EXAMPLE"] { assert!(telling(t), "{t}"); }
        for t in ["postgres", "482913", "someone@mail.example.com", "https://a.example/x1", "us-east-1", "deploy-bot", "my-project-12345", "10.0.1.8:8141"] { assert!(!telling(t), "{t}"); }
    }
}
