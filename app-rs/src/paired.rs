//! Discovery and pinned transport for the always-on server. Shared by chat relay,
//! Markdown preferences, updates and UI sync. No background polling here.

use crate::prelude::*;

pub fn now_ms() -> u64 {
    paths::unix(SystemTime::now()).as_millis() as u64
}

pub fn local_node_id() -> String {
    rc::identity().str("id").nonblank().unwrap_or("local").to_string()
}

/// RFC 3986 percent-encoding for URL query parameter values.
pub fn encode_query_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(all(feature = "window", not(test)))]
const SERVER_CACHE_HIT_TTL: Duration = secs(30);
#[cfg(all(feature = "window", not(test)))]
const SERVER_CACHE_MISS_TTL: Duration = secs(10);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerPeer {
    pub id: String,
    pub name: String,
}

#[cfg(feature = "window")]
static SERVER_CACHE: Mutex<Option<(Instant, Option<ServerPeer>)>> = Mutex::new(None);

/// Picks the first paired, online always-on server (`always_on_capable == true`).
pub fn select_always_on_peer<F>(machines: &Value, mut fetch_status: F) -> Option<ServerPeer>
where
    F: FnMut(&str) -> Option<Value>,
{
    let list = machines["machines"].as_array()?;
    for m in list {
        if m["paired"].as_bool() != Some(true) || m["online"].as_bool() != Some(true) {
            continue;
        }
        let Some(id) = m.str("id").nonempty() else { continue };
        let Some(st) = fetch_status(id) else { continue };
        if st["always_on_capable"].as_bool() == Some(true) {
            let name = m.str("name")
                .nonblank()
                .or_else(|| st.str("here").nonblank())
                .unwrap_or(id)
                .to_string();
            return Some(ServerPeer { id: id.to_string(), name });
        }
    }
    None
}

/// Clears the cached server peer after a transport failure so the next call re-probes immediately.
pub fn invalidate_server_peer() {
    #[cfg(feature = "window")]
    {
        if let Ok(mut g) = SERVER_CACHE.lock() {
            *g = None;
        }
    }
}

/// Non-blocking snapshot of the currently cached authoritative server peer (desktop only).
pub fn cached_server_peer() -> Option<ServerPeer> {
    #[cfg(feature = "window")]
    {
        SERVER_CACHE.lock().ok().and_then(|g| g.as_ref().and_then(|(_, p)| p.clone()))
    }
    #[cfg(not(feature = "window"))]
    {
        None
    }
}

/// Resolves the paired always-on server on desktop builds; always `None` on headless servers
/// and in unit tests.
pub fn primary_server_peer() -> Option<ServerPeer> {
    #[cfg(any(not(feature = "window"), test))]
    {
        None
    }
    #[cfg(all(feature = "window", not(test)))]
    {
        let now = Instant::now();
        if let Ok(g) = SERVER_CACHE.lock() {
            if let Some((checked_at, ref peer)) = *g {
                let ttl = if peer.is_some() { SERVER_CACHE_HIT_TTL } else { SERVER_CACHE_MISS_TTL };
                if now.duration_since(checked_at) < ttl {
                    return peer.clone();
                }
            }
        }
        let machines = crate::remote_client::api_machines();
        let peer = select_always_on_peer(&machines, |id| remote_get(id, "/api/status"));
        if let Ok(mut g) = SERVER_CACHE.lock() {
            *g = Some((Instant::now(), peer.clone()));
        }
        peer
    }
}

fn remote_call(peer_id: &str, method: &str, path: &str, headers: &[(String, String)], raw: &[u8]) -> Option<Value> {
    let ans = crate::remote_client::forward(crate::remote_client::book(), peer_id, method, path, headers, raw);
    if ans.status != 200 {
        if ans.status == 0 || ans.status >= 500 {
            invalidate_server_peer();
        }
        return None;
    }
    serde_json::from_reader::<_, Value>(ans.body).ok()
}

/// Forwards a `GET` request to a paired peer over pinned TLS.
pub fn remote_get(peer_id: &str, path: &str) -> Option<Value> {
    remote_call(peer_id, "GET", path, &[], &[])
}

/// Forwards a JSON `POST` request to a paired peer over pinned TLS.
pub fn remote_post(peer_id: &str, path: &str, body: &Value) -> Option<Value> {
    let raw = body.to_string().into_bytes();
    remote_call(peer_id, "POST", path, &[("Content-Type".into(), "application/json".into())], &raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_queries_escape_separators_and_utf8() {
        assert_eq!(encode_query_component("a/b & café?"), "a%2Fb%20%26%20caf%C3%A9%3F");
    }

    #[test]
    fn select_always_on_peer_ignores_desktops_and_offline_hosts() {
        let machines = json!({
            "machines": [
                { "id": "mac-1", "name": "MacBook", "paired": true, "online": true },
                { "id": "srv-off", "name": "OfflineSrv", "paired": true, "online": false },
                { "id": "srv-unpaired", "name": "NewSrv", "paired": false, "online": true },
                { "id": "dockert1", "name": "dockert1", "paired": true, "online": true }
            ]
        });
        let picked = select_always_on_peer(&machines, |id| match id {
            "mac-1" => Some(json!({"ok": true, "always_on_capable": false, "here": "MacBook"})),
            "dockert1" => Some(json!({"ok": true, "always_on_capable": true, "here": "dockert1"})),
            _ => None,
        });
        assert_eq!(picked, Some(ServerPeer { id: "dockert1".into(), name: "dockert1".into() }));
        assert_eq!(primary_server_peer(), None, "headless server and tests never proxy");
    }
}
