//! MCP Events, the way ChatGPT's dots are woken (developers.openai.com/plugins/build/mcp-events, December 2026): the bot
//! subscribes at the door with an address and a secret, and an event is posted there, signed as Standard Webhooks are.
//! The event only says that there is a message, and which: its words are read with `fridae_inbox`, as OpenAI asks.

use base64::Engine;
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use ureq::unversioned::{resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver}, transport::{DefaultConnector, NextTimeout}};

use super::{POST, Service, arrived, edit, hash, one};
use crate::prelude::*;

pub const NAME: &str = "message.created";
/// How long one lasts before it is asked for again, when it does not say; and the least it can ask for.
const LASTS: f64 = 7.0 * 24.0 * 3600.0;
const LEAST: f64 = 3600.0;
/// One that is to last for good. (Year 9999.)
const FOR_GOOD: f64 = 253_402_300_799.0;
/// A new secret and the one before it both count for so long.
const BOTH: f64 = 600.0;
const MOST: usize = 5;
/// An event that did not surely arrive is sent again after each of these.
const AGAIN: [Duration; 2] = if cfg!(test) { [millis(20), millis(20)] } else { [secs(2), secs(8)] };

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Sub {
    pub id: String,
    pub url: String,
    pub secret: String,
    pub until: f64,
    /// the secret before this one, and until when it is signed with too
    pub old: String,
    pub old_until: f64,
}

pub fn live(subs: &[Sub]) -> Option<&Sub> { let now = paths::now_secs(); subs.iter().rev().find(|s| s.until > now) }

pub fn list() -> Value {
    json!({"events": [{
        "name": NAME, "description": "Fridae has a new message for you, from the user or from one of their projects. Read it with the tool fridae_inbox, passing its turn, do what it asks, and answer with fridae_reply.",
        "delivery": ["webhook"], "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
        "payloadSchema": {"type": "object", "properties": {"turn": {"type": "string"}, "title": {"type": "string"}}, "required": ["turn", "title"], "additionalProperties": false},
    }]})
}

fn inside(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.is_loopback() || v.is_unspecified() || v.is_link_local() || v.is_private() || v.is_broadcast() || v.is_multicast() || (v.octets()[0] == 100 && v.octets()[1] & 0xc0 == 64) || v.octets()[0] == 0,
        IpAddr::V6(v) => v.is_loopback() || v.is_unspecified() || v.is_multicast() || v.segments()[0] & 0xfe00 == 0xfc00 || v.segments()[0] & 0xffc0 == 0xfe80 || v.to_ipv4_mapped().or_else(|| v.to_ipv4()).is_some_and(|m| inside(IpAddr::V4(m))),
    }
}
/// Only addresses anyone can reach: the app must not be made to call into the user's own network.
fn outside(url: &str) -> Result<String> {
    let url = crate::server_hooks::validate_http_url(url)?;
    if cfg!(test) && url.starts_with("http://hook.test:") { return Ok(url.replace("hook.test", "127.0.0.1")); }
    if !url.starts_with("https://") || url.contains('#') { bail!("invalid_url"); }
    Ok(url)
}
/// Looks an address up as usual, and gives only what is outside. (The connection is made to just that, so an answer that changes
/// between the look and the call leads nowhere else.)
#[derive(Debug)]
struct Outside;
impl Resolver for Outside {
    fn resolve(&self, uri: &ureq::http::Uri, config: &ureq::config::Config, timeout: NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let found = DefaultResolver::default().resolve(uri, config, timeout)?;
        if !cfg!(test) || uri.scheme_str() == Some("https") { if found.iter().any(|a| inside(a.ip())) { return Err(ureq::Error::BadUri(INSIDE.into())); } }
        Ok(found)
    }
}
const INSIDE: &str = "not a public address";

fn signed(sub: &Sub, id: &str, body: &str) -> Result<Result<ureq::http::Response<ureq::Body>, ureq::Error>> {
    let now = paths::now_secs();
    let at = (now as i64).to_string();
    let sign = |s: &str| secret(s).map(|k| format!("v1,{}", base64::engine::general_purpose::STANDARD.encode(crate::remote_common::hmac_sha256(&k, format!("{id}.{at}.{body}").as_bytes()))));
    let mut signs = sign(&sub.secret).ok_or("bad secret")?;
    if sub.old_until > now && let Some(old) = sign(&sub.old) { signs = format!("{signs} {old}"); }
    let web = ureq::Agent::with_parts(rc::http_client(POST.min(10)).max_redirects(0).http_status_as_error(false).proxy(None).build(), DefaultConnector::default(), Outside);
    Ok(web.post(&outside(&sub.url)?)
        .header("Content-Type", "application/json").header("User-Agent", "fridae").header("webhook-id", id).header("webhook-timestamp", &at)
        .header("webhook-signature", &signs).header("X-MCP-Subscription-Id", &sub.id).send(body))
}
/// `whsec_` and 24 to 64 bytes in base64.
fn secret(s: &str) -> Option<Vec<u8>> { base64::engine::general_purpose::STANDARD.decode(s.strip_prefix("whsec_")?).ok().filter(|k| (24..=64).contains(&k.len())) }

/// `events/subscribe`. The address has to show that it wants this before anything is sent there. An error is the
/// JSON-RPC code, its words, and the draft's `reason`.
pub fn subscribe(service: &str, p: &Value) -> Result<Value, (i64, String, &'static str)> {
    let no = |why: &str| (-32602, why.to_string(), "");
    if p.text("name") != NAME { return Err(no("There is no such event. See events/list.")); }
    if p["arguments"].as_object().is_some_and(|a| !a.is_empty()) { return Err(no("This event takes no arguments.")); }
    let d = &p["delivery"];
    if d.text("mode") != "webhook" { return Err(no("Only webhook delivery is supported.")); }
    if secret(d.text("secret")).is_none() { return Err(no("The secret must be whsec_ and 24 to 64 bytes in base64.")); }
    let url = d.text("url");
    let now = paths::now_secs();
    // (`ttlMs`: for how long it asks. null is for good, and never more than it asked for)
    let until = match &p["ttlMs"] { Value::Null if p.get("ttlMs").is_some() => FOR_GOOD, v => now + v.as_f64().map_or(LASTS, |ms| (ms / 1000.0).clamp(LEAST, 366.0 * 24.0 * 3600.0)) };
    let mut sub = Sub { id: format!("sub_{}", &hash(&format!("{service}\n{url}\n{NAME}"))[..24]), url: url.into(), secret: d.text("secret").into(), until, ..Default::default() };
    let was = one(service, |s| s.subs.iter().find(|x| x.id == sub.id && x.until > now).cloned()).flatten();
    if let Some(w) = was.as_ref().filter(|w| w.secret != sub.secret) { (sub.old, sub.old_until) = (w.secret.clone(), now + BOTH); }
    else if let Some(w) = &was { (sub.old, sub.old_until) = (w.old.clone(), w.old_until); }
    // (the address showed before that it wants this)
    let known = was.is_some();
    if !known {
        let bad = |why: &'static str| (-32015, "The callback could not be verified.".to_string(), why);
        let challenge = paths::random_hex(16);
        let answer = signed(&sub, &format!("msg_verification_{}", &challenge[..12]), &json!({"type": "verification", "challenge": challenge}).to_string()).map_err(|_| bad("invalid_url"))?;
        let mut answer = answer.map_err(|e| bad(match e { ureq::Error::Timeout(_) => "timeout", ureq::Error::BadUri(_) => "invalid_url", _ => "unreachable" }))?;
        let said = answer.status().is_success().then(|| answer.body_mut().with_config().limit(10_000).read_to_string().ok()).flatten().and_then(|t| parse_json(&t));
        // (hashes are compared, so how long it takes says nothing)
        if said.is_none_or(|v| hash(v.text("challenge")) != hash(&challenge)) { return Err(bad("challenge_failed")); }
    }
    let until = sub.until;
    let id = sub.id.clone();
    edit(service, |s| {
        s.subs.retain(|x| x.id != sub.id && x.until > paths::now_secs());
        while s.subs.len() >= MOST { s.subs.remove(0); }
        s.tools = true;
        s.subs.push(mem::take(&mut sub));
        s.error.clear();
    });
    Ok(json!({"id": id, "refreshBefore": if until >= FOR_GOOD { Value::Null } else { json!(crate::civil::iso(until as i64)) }, "cursor": null, "truncated": false}))
}
pub fn unsubscribe(service: &str, p: &Value) -> Value {
    let (id, url) = (p.text("id"), p["delivery"].text("url"));
    edit(service, |s| s.subs.retain(|x| !(x.id == id || (!url.is_empty() && x.url == url))));
    json!({})
}

/// Tell the bot that there is a message. `again`: once more, for one that it did not come to read.
pub fn send(s: &Service, turn: &str, title: &str, again: bool) -> Result<bool> {
    let id = format!("evt_{turn}{}", if again { "_2" } else { "" });
    let sub = live(&s.subs).ok_or("{it} no longer listens. Ask it to listen for messages from Fridae again.")?;
    let body = json!({"eventId": id, "name": NAME, "timestamp": crate::civil::iso(paths::now_secs() as i64), "data": {"turn": turn, "title": title}, "cursor": null}).to_string();
    let (mut later, mut gone) = (AGAIN.iter(), false);
    let went = loop {
        // (the same event under the same id, signed anew: it is known there as one)
        let went = signed(sub, &id, &body).map_err(|_| "{it} gave an address that cannot be used.".to_string())?;
        let code = went.as_ref().map_or(0, |r| r.status().as_u16());
        gone = gone || matches!(code, 404 | 410);
        let passing = matches!(code, 0 | 408 | 429 | 500..) && !matches!(&went, Err(ureq::Error::BadUri(_)));
        match later.next().filter(|_| passing) { Some(wait) => sleep(*wait), None => break arrived(went) }
    };
    if gone {
        // the address is gone: it has to subscribe again
        edit(&s.id, |x| x.subs.retain(|y| y.id != sub.id));
        bail!("{{it}} no longer listens. Ask it to listen for messages from Fridae again.");
    }
    went
}
