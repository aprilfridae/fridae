//! MCP Events, the way ChatGPT's dots are woken (developers.openai.com/plugins/build/mcp-events, December 2026): the bot
//! subscribes at the door with an address and a secret, and an event is posted there, signed as Standard Webhooks are.
//! The event only says that there is a message, and which: its words are read with `fridae_inbox`, as OpenAI asks.

use base64::Engine;
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, ToSocketAddrs};

use super::{POST, Service, arrived, edit, hash, one};
use crate::prelude::*;

pub const NAME: &str = "message.created";
/// How long one lasts before it is asked for again.
const LASTS: f64 = 7.0 * 24.0 * 3600.0;
const MOST: usize = 5;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Sub { pub id: String, pub url: String, pub secret: String, pub until: f64 }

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
    if !url.starts_with("https://") { bail!("invalid_url"); }
    let host = url[8..].split(['/', '?', '#']).next().unwrap_or("");
    let at = if host.rsplit(':').next().is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())) && !host.ends_with(']') { host.to_string() } else { format!("{host}:443") };
    let ips: Vec<IpAddr> = at.to_socket_addrs().map_err(|_| "unreachable")?.map(|a| a.ip()).collect();
    if ips.is_empty() || ips.iter().any(|ip| inside(*ip)) { bail!("invalid_url"); }
    Ok(url)
}

fn signed(sub: &Sub, id: &str, body: &str) -> Result<Result<ureq::http::Response<ureq::Body>, ureq::Error>> {
    let key = secret(&sub.secret).ok_or("bad secret")?;
    let at = (paths::now_secs() as i64).to_string();
    let sign = base64::engine::general_purpose::STANDARD.encode(crate::remote_common::hmac_sha256(&key, format!("{id}.{at}.{body}").as_bytes()));
    Ok(rc::http_client(POST.min(10)).max_redirects(0).http_status_as_error(false).build().new_agent().post(&outside(&sub.url)?)
        .header("Content-Type", "application/json").header("User-Agent", "fridae").header("webhook-id", id).header("webhook-timestamp", &at)
        .header("webhook-signature", &format!("v1,{sign}")).header("X-MCP-Subscription-Id", &sub.id).send(body))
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
    let mut sub = Sub { id: format!("sub_{}", &hash(&format!("{service}\n{url}\n{NAME}"))[..24]), url: url.into(), secret: d.text("secret").into(), until: paths::now_secs() + LASTS };
    let known = one(service, |s| s.subs.iter().any(|x| x.id == sub.id && x.secret == sub.secret && x.until > paths::now_secs())) == Some(true);
    if !known {
        let bad = |why: &'static str| (-32015, "The callback could not be verified.".to_string(), why);
        let challenge = paths::random_hex(16);
        let answer = signed(&sub, &format!("msg_verification_{}", &challenge[..12]), &json!({"type": "verification", "challenge": challenge}).to_string()).map_err(|_| bad("invalid_url"))?;
        let mut answer = answer.map_err(|e| bad(if matches!(e, ureq::Error::Timeout(_)) { "timeout" } else { "unreachable" }))?;
        let said = answer.status().is_success().then(|| answer.body_mut().with_config().limit(10_000).read_to_string().ok()).flatten().and_then(|t| parse_json(&t));
        // (hashes are compared, so how long it takes says nothing)
        if said.is_none_or(|v| hash(v.text("challenge")) != hash(&challenge)) { return Err(bad("challenge_failed")); }
    }
    let until = sub.until;
    let id = sub.id.clone();
    edit(service, |s| {
        s.subs.retain(|x| x.id != sub.id && x.until > paths::now_secs());
        while s.subs.len() >= MOST { s.subs.remove(0); }
        s.subs.push(mem::take(&mut sub));
        s.error.clear();
    });
    Ok(json!({"id": id, "refreshBefore": crate::civil::iso(until as i64), "cursor": null, "truncated": false}))
}
pub fn unsubscribe(service: &str, p: &Value) -> Value {
    let (id, url) = (p.text("id"), p["delivery"].text("url"));
    edit(service, |s| s.subs.retain(|x| !(x.id == id || (!url.is_empty() && x.url == url))));
    json!({})
}

/// Tell the bot that there is a message.
pub fn send(s: &Service, turn: &str, title: &str) -> Result<bool> {
    let sub = live(&s.subs).ok_or("{it} no longer listens. Ask it to listen for messages from Fridae again.")?;
    let body = json!({"eventId": format!("evt_{turn}"), "name": NAME, "timestamp": crate::civil::iso(paths::now_secs() as i64), "data": {"turn": turn, "title": title}, "cursor": null}).to_string();
    let went = arrived(signed(sub, &format!("evt_{turn}"), &body).map_err(|_| "{it} gave an address that cannot be used.".to_string())?);
    if went.as_ref().is_err_and(|e| e.contains("does not know")) {
        // the address is gone: it has to subscribe again
        edit(&s.id, |x| x.subs.retain(|y| y.id != sub.id));
        bail!("{{it}} no longer listens. Ask it to listen for messages from Fridae again.");
    }
    went
}
