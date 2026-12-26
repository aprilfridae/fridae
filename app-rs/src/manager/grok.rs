//! The user's Grok Bot as a project's manager. A Bot runs on xAI's computers and has no API to call it, so the two
//! directions are different things: a message goes out as a call to a webhook that starts one of the Bot's routines
//! (which answers 200 and nothing more), and the answer comes back when the Bot calls `manager_reply` at the door
//! (`super::door`). In between the chat's turn is open, as with any AI.

use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::change;
use crate::prelude::*;

const POST: u64 = 20;
/// How long a turn stays open for an answer. An answer after that still reaches the chat, as a message of its own.
const ANSWER: Duration = secs(30 * 60);

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Link {
    /// where the Bot reaches this app: the user's own https address, which leads to the door
    pub address: String,
    pub hook: String,
    pub hook_key: String,
    /// SHA-256 of the key the Bot shows at the door; the key itself is shown once and not kept
    pub key_hash: String,
    pub sent: f64,
    pub heard: f64,
    pub error: String,
}

impl Link {
    pub fn json(&self) -> Value {
        json!({"address": self.address, "hook": self.hook, "hook_key": if self.hook_key.is_empty() { "" } else { "saved" }, "key": !self.key_hash.is_empty(),
               "sent": self.sent, "heard": self.heard, "error": self.error, "door": format!("http://127.0.0.1:{}", super::door::PORT)})
    }
}

/// The turn each chat waits for the Bot with: its id, and the answer once it is there.
type Turn = (String, Option<String>);
static TURNS: Mutex<Option<HashMap<String, Turn>>> = Mutex::new(None);
static ANSWERED: Condvar = Condvar::new();
/// How a connection test's id begins: its answer is not for the chat.
const TEST: &str = "test-";

fn https(raw: &str, what: &str) -> Result<String> {
    let url = raw.trim();
    if url.is_empty() { return Ok(String::new()); }
    if !url.starts_with("https://") || url.len() > 2000 { bail!("{what} must start with https://."); }
    crate::server_hooks::validate_http_url(url)
}

/// The panel's settings for it: `address`, `hook`, `hook_key`, `new_key` and `test`.
pub fn set(project: &str, body: &Value) -> Result<Object> {
    let (address, hook) = (body.str("address").map(|a| https(a, "The address")).transpose()?, body.str("hook").map(|h| https(h, "The webhook")).transpose()?);
    let hook_key = body.str("hook_key").map(|k| k.trim().trim_start_matches("Bearer ").trim().to_string());
    if hook_key.as_ref().is_some_and(|k| k.is_empty() || k.len() > 1000 || k.chars().any(|c| c.is_control() || c == ' ')) { bail!("That does not look like the webhook's key."); }
    let mut out = Map::new();
    let new = (body["new_key"] == true).then(|| {
        let mut raw = [0u8; 32];
        getrandom::fill(&mut raw).map_err(|e| format!("No key could be made: {e}"))?;
        Ok::<String, String>(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw))
    }).transpose()?;
    change(project, |m| {
        let g = &mut m.grok;
        if let Some(a) = address { g.address = a; }
        if let Some(h) = hook { if h != g.hook { (g.sent, g.heard) = (0.0, 0.0); } g.hook = h; g.error.clear(); }
        if let Some(k) = hook_key { g.hook_key = k; g.error.clear(); }
        if let Some(k) = &new { g.key_hash = hash(k); }
    }).ok_or("This project has no manager.")?;
    if let Some(k) = new { out.insert("key".into(), json!(k)); }
    super::door::start();
    if body["test"] == true { send(project, &format!("{TEST}{}", paths::random_hex(4)), "This is a test from Fridae. Answer it with the text: Connected.")?; }
    Ok(out)
}

pub fn hash(key: &str) -> String { paths::hex(&Sha256::digest(key.as_bytes())) }

/// Start the Bot's routine with a message. 200 means that it took it, not that it is done.
fn send(project: &str, turn: &str, text: &str) -> Result {
    let m = super::of_project(project).ok_or("This project has no manager.")?;
    if m.grok.hook.is_empty() || m.grok.hook_key.is_empty() { bail!("Grok Bot is not connected yet. Open the project's panel to connect it."); }
    let body = json!({"from": "Fridae", "project": projects::name_of(&m.project), "turn": turn, "message": text,
        "then": "Work with the Fridae tools, and always end by calling manager_reply with this turn and what the user should read."});
    let went = rc::http_client(POST).max_redirects(0).http_status_as_error(false).build().new_agent()
        .post(&m.grok.hook).header("Authorization", &format!("Bearer {}", m.grok.hook_key)).header("User-Agent", "fridae").send_json(body);
    let failed = match went {
        // (never the answer's own words: they could hold the key)
        Ok(r) => match r.status().as_u16() {
            200..=299 => None,
            401 | 403 => Some("Grok Bot refused the webhook's key. Copy it again from the routine.".to_string()),
            404 => Some("Grok Bot does not know that webhook. Copy its URL again from the routine.".to_string()),
            429 => Some("Grok Bot is over its limit of runs for this hour.".to_string()),
            code => Some(format!("Grok Bot did not take the message (error {code}).")),
        },
        Err(_) => Some("Grok Bot could not be reached.".to_string()),
    };
    change(project, |m| {
        m.grok.error = failed.clone().unwrap_or_default();
        if failed.is_none() { m.grok.sent = paths::now_secs(); }
    });
    failed.map_or(Ok(()), Err)
}

/// One turn: the message goes out, and this waits for the answer. `over`: the turn was stopped or the chat closed.
pub fn turn(project: &str, chat: &str, text: &str, over: impl Fn() -> bool) -> Result<String> {
    let id = paths::random_hex(4);
    lock(&TURNS).get_or_insert_with(HashMap::new).insert(chat.to_string(), (id.clone(), None));
    let got = send(project, &id, text).and_then(|()| {
        let end = Instant::now() + ANSWER;
        loop {
            {
                let held = lock(&TURNS);
                let held = ANSWERED.wait_for(held, millis(300));
                if let Some((_, Some(reply))) = held.as_ref().and_then(|t| t.get(chat)) { return Ok(reply.clone()); }
            }
            if over() { return Ok(String::new()); }
            // the user gave the manager to someone else, or switched it off: no answer can come in any more
            if !super::of_project(project).is_some_and(|m| m.grok_runs()) { return Err("Grok Bot no longer runs this manager, so this was left unanswered.".into()); }
            if Instant::now() >= end { return Err("Grok Bot took the message but has not answered in 30 minutes. Look at the routine in Grok Bot. If it still answers, that comes here.".into()); }
        }
    });
    if let Some(t) = lock(&TURNS).as_mut() { t.remove(chat); }
    got
}

/// What the Bot says to the user. `turn`: the message it answers. The open turn's answer ends that turn; one that comes
/// too late, or without being asked, is a message of its own.
pub fn answered(project: &str, turn: &str, text: &str) -> Result {
    let text = clamp_chars(text.trim(), 40_000);
    if text.is_empty() { bail!("Pass the text the user should read."); }
    let chat = change(project, |m| {
        (m.grok.heard, m.grok.error) = (paths::now_secs(), String::new());
        m.chat.clone()
    }).ok_or("This project has no manager.")?;
    if turn.starts_with(TEST) { return Ok(()); }
    {
        let mut held = lock(&TURNS);
        // (a Bot that forgot to say which turn it means the open one)
        if let Some((id, slot @ None)) = held.as_mut().and_then(|t| t.get_mut(&chat)) && (turn.is_empty() || turn == id) {
            *slot = Some(text);
            ANSWERED.notify_all();
            return Ok(());
        }
    }
    let a = agents::get(&chat).or_else(|| agents::open_chat(&chat)).ok_or("The manager's chat is closed.")?;
    a.said_by("Grok Bot", &text);
    Ok(())
}
