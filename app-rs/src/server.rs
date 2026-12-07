//! The local server the window's page talks to. It only listens on 127.0.0.1
//! and only answers requests that carry this run's secret token.

use std::{
    fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use tiny_http::{Header, Method, Request, Response, Server};

use crate::{
    agents::{self, MODELS},
    antigravity,
    attach, board, codex, cursor, expert_ai, media, opencode,
    paths::{self, PATHS, VERSION},
    plugin, projects, promo, promo_tab, studio_run, studio_watch, team, textures, update, usage,
};

// the diagnostic report (Settings › About) and the first run's welcome card
mod diag;
mod first_run;

type Reply = Response<Cursor<Vec<u8>>>;

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).unwrap_or_else(|_| {
        let safe: String = value.chars().filter(|c| c.is_ascii_graphic() || *c == ' ').collect();
        Header::from_bytes(name.as_bytes(), safe.as_bytes()).expect("ASCII header")
    })
}

pub fn reply(code: u16, body: Vec<u8>, ctype: &str) -> Reply {
    Response::from_data(body).with_status_code(code).with_header(header("Content-Type", ctype)).with_header(header("Cache-Control", "no-store"))
}

pub fn send_json(v: Value) -> Reply {
    reply(200, v.to_string().into_bytes(), "application/json")
}

fn refuse(code: u16, why: &str) -> Reply {
    reply(code, json!({"error": why}).to_string().into_bytes(), "application/json")
}

fn not_found() -> Reply {
    refuse(404, "not found")
}

pub fn forbidden() -> Reply {
    refuse(403, "forbidden")
}

/// A request header's value, or "" when it was not sent.
pub fn head(req: &Request, name: &'static str) -> String {
    req.headers().iter().find(|h| h.field.equiv(name)).map(|h| h.value.as_str().to_string()).unwrap_or_default()
}

/// The request was addressed to this computer by its local name, as our own page and plugin do.
pub fn is_local(req: &Request) -> bool {
    matches!(head(req, "Host").split(':').next().unwrap_or(""), "127.0.0.1" | "localhost")
}

/// The request's body as JSON ({} when it is missing or malformed), reading at most `limit` bytes.
pub fn body_json(req: &mut Request, limit: u64) -> Value {
    let mut raw = Vec::new();
    let _ = req.as_reader().take(limit).read_to_end(&mut raw);
    serde_json::from_slice(&raw).unwrap_or_else(|_| json!({}))
}

fn safe_segment(raw: &str) -> Option<String> {
    let seg = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let decoded = unescape(seg);
    if decoded.is_empty() || decoded == "." || decoded == ".." || decoded.contains(['/', '\\', '\0']) {
        return None;
    }
    if paths::base_name(&decoded) != decoded {
        return None;
    }
    Some(decoded)
}

fn is_scriptable_type(ctype: &str) -> bool {
    let base = ctype.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    matches!(
        base.as_str(),
        "text/html" | "application/xhtml+xml" | "image/svg+xml" | "text/javascript" | "application/javascript" | "text/xml" | "application/xml" | "text/ecmascript"
    ) || base.ends_with("+xml")
        || base.contains("script")
}

fn is_compressible_type(ctype: &str) -> bool {
    let base = ctype.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    base.starts_with("text/")
        || matches!(
            base.as_str(),
            "application/json" | "application/javascript" | "application/xml" | "image/svg+xml" | "application/wasm"
        )
}

fn accepts_gzip(accept_encoding: &str) -> bool {
    accept_encoding.split(',').any(|part| {
        let mut it = part.trim().split(';');
        let enc = it.next().unwrap_or("").trim();
        if !enc.eq_ignore_ascii_case("gzip") {
            return false;
        }
        // Reject explicit q=0
        !it.any(|p| p.trim().strip_prefix("q=").is_some_and(|q| q.trim().parse::<f32>().ok() == Some(0.0)))
    })
}

/// RFC 5987 Content-Disposition header with ASCII fallback + UTF-8 percent-encoded `filename*`.
fn attachment_disposition(path: &Path) -> String {
    let raw = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let ascii: String = raw
        .chars()
        .filter(|c| (c.is_ascii_graphic() || *c == ' ') && *c != '"' && *c != '\\' && *c != ';')
        .collect();
    let fallback = if ascii.is_empty() { "attachment".to_string() } else { ascii };
    let needs_utf8 = !raw.is_empty() && raw != fallback;
    if !needs_utf8 {
        return format!("attachment; filename=\"{fallback}\"");
    }
    let mut enc = String::with_capacity(raw.len() * 3);
    for b in raw.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(*b, b'-' | b'_' | b'.' | b'~') {
            enc.push(*b as char);
        } else {
            enc.push_str(&format!("%{:02X}", b));
        }
    }
    format!("attachment; filename=\"{fallback}\"; filename*=UTF-8''{enc}")
}

fn content_type_for(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase().as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "woff2" => "font/woff2",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "svg" => "image/svg+xml",
        "xml" => "application/xml; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "txt" | "md" | "log" | "csv" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// Stream a file from disk (never buffering whole large files in RAM), with `gzip` compression for compressible
/// assets >= 1024B, `ETag`/`304`, `Last-Modified`, RFC-correct `Range`/`If-Range`, `HEAD`, `nosniff`, and RFC 5987
/// attachment names.
fn send_file_stream(
    path: PathBuf,
    if_none_match: &str,
    accept_encoding: &str,
    range: &str,
    if_range: &str,
    cache_ctl: &str,
    sandbox: bool,
    as_attachment: bool,
    head_only: bool,
) -> media::Streamed {
    use std::io::{Seek, SeekFrom};
    let ctype = content_type_for(&path);
    let scriptable = sandbox && is_scriptable_type(ctype);
    let effective_ctype = if scriptable { "text/plain; charset=utf-8" } else { ctype };
    let Ok(mut file) = fs::File::open(&path) else {
        return media::missing();
    };
    let Ok(meta) = file.metadata() else {
        return media::missing();
    };
    if !meta.is_file() {
        return media::missing();
    }
    let len = meta.len();
    let tag = media::file_etag(&meta);
    let last_mod = meta.modified().ok().map(media::http_date);

    if !if_none_match.is_empty() && if_none_match.split(',').any(|p| p.trim() == tag) {
        let mut headers = vec![
            header("ETag", &tag),
            header("Cache-Control", cache_ctl),
            header("X-Content-Type-Options", "nosniff"),
        ];
        if let Some(ref lm) = last_mod {
            headers.push(header("Last-Modified", lm));
        }
        return Response::new(tiny_http::StatusCode(304), headers, Box::new(std::io::empty()), Some(0), None);
    }

    let mut headers = vec![
        header("Content-Type", effective_ctype),
        header("Cache-Control", cache_ctl),
        header("ETag", &tag),
        header("Accept-Ranges", "bytes"),
        header("X-Content-Type-Options", "nosniff"),
    ];
    if let Some(ref lm) = last_mod {
        headers.push(header("Last-Modified", lm));
    }
    if sandbox {
        headers.push(header("Content-Security-Policy", "sandbox"));
        if as_attachment && scriptable {
            headers.push(header("Content-Disposition", &attachment_disposition(&path)));
        }
    }

    let if_range_ok = {
        let ir = if_range.trim();
        ir.is_empty() || ir == tag || last_mod.as_deref() == Some(ir)
    };
    let parsed_range = if if_range_ok { media::byte_range(range, len) } else { None };
    if let Some(res) = parsed_range {
        match res {
            Err(()) => {
                return Response::new(
                    tiny_http::StatusCode(416),
                    vec![header("Content-Range", &format!("bytes */{len}")), header("Content-Type", "text/plain")],
                    Box::new(std::io::empty()),
                    Some(0),
                    None,
                );
            }
            Ok((start, end)) => {
                let n = end - start + 1;
                headers.push(header("Content-Range", &format!("bytes {start}-{end}/{len}")));
                if head_only {
                    return Response::new(tiny_http::StatusCode(206), headers, Box::new(std::io::empty()), Some(n as usize), None);
                }
                if file.seek(SeekFrom::Start(start)).is_err() {
                    return media::missing();
                }
                return Response::new(tiny_http::StatusCode(206), headers, Box::new(file.take(n)), Some(n as usize), None);
            }
        }
    }

    let compressible = len >= 1024 && is_compressible_type(effective_ctype);
    if compressible {
        headers.push(header("Vary", "Accept-Encoding"));
    }
    if head_only {
        return Response::new(tiny_http::StatusCode(200), headers, Box::new(std::io::empty()), Some(len as usize), None);
    }
    if compressible && accepts_gzip(accept_encoding) {
        headers.push(header("Content-Encoding", "gzip"));
        let gz = flate2::read::GzEncoder::new(file, flate2::Compression::new(6));
        return Response::new(tiny_http::StatusCode(200), headers, Box::new(gz), None, None);
    }
    Response::new(tiny_http::StatusCode(200), headers, Box::new(file), Some(len as usize), None)
}

/// Resolve static UI / image / attachment routes to `(path, cache_control, sandbox, as_attachment)`.
fn resolve_static_file(path: &str) -> Option<(PathBuf, &'static str, bool, bool)> {
    let ui = PATHS.kit.join("ui");
    let name = paths::base_name(path);
    if path == "/" {
        Some((ui.join("index.html"), "no-cache", false, false))
    } else if path.starts_with("/fonts/") {
        Some((ui.join("fonts").join(name), "public, max-age=3600", false, false))
    } else if path == "/logo.png" {
        Some((ui.join("logo.png"), "public, max-age=3600", false, false))
    } else if path == "/app.js" || path == "/app.css" || path == "/graph3d.js" || path == "/themes.js" {
        Some((ui.join(name), "no-cache", false, false))
    } else if let Some(rest) = path.strip_prefix("/chunks/") {
        safe_segment(rest).map(|seg| (ui.join("chunks").join(seg), "public, max-age=31536000, immutable", false, false))
    } else if let Some(rest) = path.strip_prefix("/img/") {
        safe_segment(rest).map(|seg| (paths::work("chat-images").join(seg), "public, max-age=3600", true, false))
    } else if let Some(rest) = path.strip_prefix("/att/") {
        safe_segment(rest).map(|seg| (paths::work("attachments").join(seg), "public, max-age=3600", true, true))
    } else {
        None
    }
}

#[cfg(test)]
fn send_file_with(path: PathBuf, if_none_match: &str, cache_ctl: &str, sandbox: bool, as_attachment: bool) -> Reply {
    let resp = send_file_stream(path, if_none_match, "", "", "", cache_ctl, sandbox, as_attachment, false);
    let code = resp.status_code().0;
    let headers: Vec<Header> = resp.headers().to_vec();
    let mut body = Vec::new();
    let _ = resp.into_reader().read_to_end(&mut body);
    let mut out = Response::from_data(body).with_status_code(code);
    for h in headers {
        out = out.with_header(h);
    }
    out
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A URL path segment with its %XX escapes decoded.
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match (b[i], s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())) {
            (b'%', Some(v)) => {
                out.push(v);
                i += 3;
            }
            (c, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// GET /media/promo/<card id>/<video|cover>: only the file the card names, streamed with byte ranges.
fn promo_media(path: &str, range: &str, if_range: &str, head_only: bool) -> media::Streamed {
    let mut parts = path.strip_prefix("/media/promo/").unwrap_or("").splitn(2, '/');
    let (id, what) = (unescape(parts.next().unwrap_or("")), parts.next().unwrap_or(""));
    match promo::media(&id, what) {
        Some((file, ctype)) => media::serve_with(&file, ctype, range, if_range, head_only),
        None => media::missing(),
    }
}

/// GET /media/promo-style/<name>: a style's still from the tool's cache, for a known style name only.
fn style_media(path: &str, range: &str, if_range: &str, head_only: bool) -> media::Streamed {
    match promo_tab::style_still(&unescape(path.strip_prefix("/media/promo-style/").unwrap_or(""))) {
        Some(file) => media::serve_with(&file, "image/jpeg", range, if_range, head_only),
        None => media::missing(),
    }
}

/// GET /media/review/<project key>/<item id>/<file>: only a picture or clip the review item lists, from its folder.
fn review_media(path: &str, range: &str, if_range: &str, head_only: bool) -> media::Streamed {
    let mut parts = path.strip_prefix("/media/review/").unwrap_or("").splitn(3, '/');
    let (key, id, file) = (unescape(parts.next().unwrap_or("")), unescape(parts.next().unwrap_or("")), unescape(parts.next().unwrap_or("")));
    match studio_run::media(&key, &id, &file) {
        Some((file, ctype)) => media::serve_with(&file, ctype, range, if_range, head_only),
        None => media::missing(),
    }
}

fn query(url: &str, key: &str) -> Option<String> {
    url.split_once('?')?.1.split('&').find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| v.to_string()))
}

/// Stale-While-Revalidate cache for Blender discovery (60s TTL, single-flight off-thread refresh so `/api/status`
/// never stalls holding a global mutex across disk probes).
fn blender_found() -> bool {
    use std::sync::atomic::{AtomicBool, Ordering};
    static CACHE: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    static REFRESHING: AtomicBool = AtomicBool::new(false);
    let cached = *CACHE.lock().unwrap_or_else(|e| e.into_inner());
    match cached {
        Some((at, found)) if at.elapsed().as_secs() < 60 => found,
        Some((_, found)) => {
            if REFRESHING.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_ok() {
                thread::spawn(|| {
                    let next = paths::find_blender().is_some();
                    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), next));
                    REFRESHING.store(false, Ordering::Release);
                });
            }
            found
        }
        None => {
            let found = paths::find_blender().is_some();
            *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), found));
            found
        }
    }
}

fn status() -> Value {
    cursor::refresh_models(); // asks Cursor again while its list is empty (signed out or offline when the app started)
    opencode::refresh_models();
    crate::signin::refresh(); // who is signed in to Claude Code, Cursor and Gemini: asked again every few minutes at most
    let default_ai = paths::default_ai();
    // Decide first_run before reading autonomous_agents_on so a brand-new install resolves consistently.
    let first_run_open = first_run::open();
    json!({
        "agent": paths::find_ai(&default_ai).is_some(),
        "ai": {"default": default_ai, "installed": {"claude": paths::find_agent().is_some(), "gemini": paths::find_antigravity().is_some(), "chatgpt": paths::find_codex().is_some(), "cursor": paths::find_cursor().is_some(), "opencode": paths::find_opencode().is_some()}, "install": crate::ai_install::state(),
               "offered": paths::AIS,
               "caps": crate::caps::table(),
               "opencode": opencode::state(),
               "sign_in": crate::signin::state(),
               "accounts": crate::accounts::state(),
               "models": {"gemini": antigravity::models().iter().map(|(id, name)| json!([id, name])).collect::<Vec<_>>(),
                          "chatgpt": codex::models().iter().map(|(id, name)| json!([id, name])).collect::<Vec<_>>(),
                          "cursor": cursor::models().iter().map(|(id, name)| json!([id, name])).collect::<Vec<_>>(),
                          "opencode": opencode::models().iter().map(|(id, name)| json!([id, name])).collect::<Vec<_>>()},
               // a Gemini chat's menu is its own account's: Google offers a used-up account Hydrogen alone
               "models_by_place": {"gemini": antigravity::models_by_place()},
               "default_models": {"claude": "opus", "gemini": antigravity::default_model(), "chatgpt": codex::default_model(), "cursor": cursor::default_model(), "opencode": opencode::default_model()}},
        "studio": paths::studio_mcp().is_some(), "blender": blender_found(),
        "busy": agents::agents().iter().any(|a| a.busy()), "max_agents": Value::Null, "slots_used": agents::slots_used(), "models": MODELS,
        "limits": crate::limits::state(), "plugin": plugin::status(), "git": projects::git_installed(), "gemini": !paths::gemini_key().is_empty(), "gemini_api": paths::gemini_api_on(), "gemini_images": paths::gemini_images_on(), "strong_lead": paths::strong_lead_on(), "compact_idle": paths::compact_idle(), "compact_after": paths::compact_after(), "swarm_ceiling": crate::swarm::ceiling(), "env_keys": paths::env_keys_on(), "settings_put_back": paths::put_back_at_start(), "alerts": crate::alerts::on(), "background_mode": paths::background_mode_on(), "version": VERSION, "update": update::state(), "commands": paths::allowed_commands(), "remote_asks": crate::remote_host::asks_waiting(),
        // a brand-new install: the empty start shows the welcome card (server/first_run.rs)
        "first_run": first_run_open,
        "autonomous_agents": paths::autonomous_agents_on(),
        "autonomous_agents_chosen": paths::autonomous_agents_chosen(),
        "web_mode": web_state().is_some(),
        "always_on_capable": crate::web_ui::ENABLED_ON_THIS_BUILD,
        "web_work_dir": web_state().map(|_| PATHS.work.display().to_string()),
    })
}

static BOOT: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| crate::remote_common::random_hex(8));

/// Writes the initial SSE response headers onto a raw `tiny_http` writer so chunks flush immediately with zero 8 KB buffering.
pub(crate) fn write_sse_head(w: &mut dyn std::io::Write, web_mode: bool) -> std::io::Result<()> {
    let mut hdr = String::from(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-cache, no-store\r\nTransfer-Encoding: chunked\r\nX-Accel-Buffering: no\r\n",
    );
    if web_mode {
        hdr.push_str("X-Frame-Options: DENY\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n");
    }
    hdr.push_str("\r\n");
    w.write_all(hdr.as_bytes())?;
    w.flush()
}

pub(crate) fn write_sse_chunk(w: &mut dyn std::io::Write, payload: &[u8]) -> std::io::Result<()> {
    if payload.is_empty() {
        return Ok(());
    }
    write!(w, "{:x}\r\n", payload.len())?;
    w.write_all(payload)?;
    w.write_all(b"\r\n")?;
    w.flush()
}

pub(crate) fn write_sse_end(w: &mut dyn std::io::Write) {
    let _ = w.write_all(b"0\r\n\r\n");
    let _ = w.flush();
}

fn serve_events_stream(req: Request, url: &str, web_mode: bool) {
    let mut cursor = query(url, "after").and_then(|v| v.parse().ok()).unwrap_or(0usize);
    let mut w = req.into_writer();
    if write_sse_head(&mut *w, web_mode).is_err() {
        return;
    }
    if write_sse_chunk(&mut *w, b": ok\n\n").is_err() {
        return;
    }
    while !agents::shutting() {
        let mut evs = agents::events_after(cursor, 15.0);
        if agents::shutting() {
            break;
        }
        if !evs.is_empty() {
            if let Some(max_id) = evs.iter().filter_map(|e| e["id"].as_u64()).max() {
                cursor = cursor.max(max_id as usize);
            }
            // Brief 20ms burst-gather window when streaming deltas so rapid multi-chat events coalesce into one chunk.
            let terminal = evs.iter().any(|e| matches!(e["kind"].as_str(), Some("done" | "error" | "user" | "ask" | "appcard" | "question")));
            if !terminal && evs.len() < 64 {
                let more = agents::events_after(cursor, 0.02);
                if !more.is_empty() {
                    if let Some(max_id) = more.iter().filter_map(|e| e["id"].as_u64()).max() {
                        cursor = cursor.max(max_id as usize);
                    }
                    evs.extend(more);
                }
            }
            let frame = format!("data: {}\n\n", json!({"events": evs, "boot": *BOOT}));
            if write_sse_chunk(&mut *w, frame.as_bytes()).is_err() {
                return;
            }
        } else if write_sse_chunk(&mut *w, b": ping\n\n").is_err() {
            return;
        }
    }
    write_sse_end(&mut *w);
}

fn get(path: &str, url: &str) -> Reply {
    if path == "/api/events" {
        let after = query(url, "after").and_then(|v| v.parse().ok()).unwrap_or(0);
        let wait = query(url, "wait").and_then(|v| v.parse().ok()).unwrap_or(20.0);
        send_json(json!({"events": agents::events_after(after, wait), "boot": *BOOT}))
    } else if path == "/api/history" {
        // `archived`: Settings › Chats' archived chats; `pinned`: the chats pinned to the top of their project
        let (chats, archived) = agents::listed_and_archived();
        send_json(json!({"pinned": agents::pinned(&chats), "chats": chats, "deleted": agents::deleted(), "archived": archived}))
    } else if path == "/api/search" {
        // search across chats: their names and what the user and the AI wrote (search.rs)
        send_json(crate::search::search(&unescape(&query(url, "q").unwrap_or_default().replace('+', " "))))
    } else if path == "/api/changes" {
        // what one turn (or several) changed in a chat's project, file by file with each diff (turns.rs)
        let chat = unescape(&query(url, "chat").unwrap_or_default());
        let project = agents::get(&chat).and_then(|a| a.project()).or_else(|| crate::turns::saved_project(&chat));
        send_json(crate::turns::api(project.as_deref(), &query(url, "before").unwrap_or_default(), &query(url, "after").unwrap_or_default()))
    } else if path == "/api/projects" {
        send_json(json!({"projects": projects::list(), "default_parent": projects::default_parent().display().to_string(), "default_parent_plain": projects::default_parent_plain().display().to_string(), "git": projects::git_installed()}))
    } else if path == "/api/status" {
        send_json(status())
    } else if path == "/api/user-theme" {
        send_json(crate::user_theme::snapshot())
    } else if path == "/api/promos" {
        send_json(promo_tab::list())
    } else if path == "/api/routines" {
        send_json(crate::routines::api_get())
    } else if path == "/api/agy-fast" {
        send_json(crate::agy_fast::status())
    } else if path == "/api/codemap" {
        // Overview's Chats map: a project's code map (`codemap`), started in the background when it has none yet
        let project = unescape(&query(url, "path").unwrap_or_default());
        if project.is_empty() || !paths::on_local_disk(&project) || !projects::known(&project) {
            send_json(json!({"none": true, "ok": false, "error": "Unknown project."}))
        } else {
            send_json(crate::codemap::view(&project))
        }
    } else if path == "/api/mentions" {
        // the message box's "@" list: a saved project's files (`codemap::files`) and the Knowledge notes
        send_json(mentions(&unescape(&query(url, "path").unwrap_or_default())))
    } else if path == "/api/skill-list" {
        // the message box's "/" list: the user's skills (`skills::names`)
        let project = unescape(&query(url, "path").unwrap_or_default());
        send_json(json!({"skills": crate::skills::names(Some(project.as_str()).filter(|p| !p.is_empty() && projects::known(p)))}))
    } else if path == "/api/chat-usage" {
        // the hover on a chat's context meter: the chat's tokens and cost so far (`usage::chat_total`)
        send_json(usage::chat_total(&unescape(&query(url, "chat").unwrap_or_default())))
    } else if path == "/api/knowledge-graph" {
        // Overview's Knowledge map: every note on the librarian's shelves and the [[links]] between them
        send_json(crate::knowledge_graph::graph())
    } else if path == "/api/knowledge-note" {
        send_json(crate::knowledge_graph::note(&unescape(&query(url, "path").unwrap_or_default())))
    } else if path == "/api/notes" {
        send_json(crate::notes::info(&unescape(&query(url, "path").unwrap_or_default())))
    } else if path == "/api/memory" {
        let kind = query(url, "kind").map(|v| unescape(&v));
        let project = query(url, "project").map(|v| unescape(&v));
        let q = query(url, "q").map(|v| unescape(&v));
        let include_guides = query(url, "include_guides").as_deref() == Some("1");
        let limit = query(url, "limit").and_then(|v| v.parse::<usize>().ok()).unwrap_or(20);
        send_json(crate::memory::api_get(kind.as_deref(), project.as_deref(), q.as_deref(), include_guides, limit))
    } else if path == "/api/github/status" {
        send_json(crate::github::status(query(url, "project").map(|p| unescape(&p)).as_deref()))
    } else if path == "/api/review" {
        send_json(studio_run::list(&unescape(&query(url, "path").unwrap_or_default())))
    } else if path == "/api/swarm" {
        // the swarm of a Lead's chat: its members and its board (the last 200 posts, or those after `since`)
        let since = query(url, "since").and_then(|v| v.parse::<f64>().ok());
        send_json(crate::swarm::api_get(&unescape(&query(url, "lead").unwrap_or_default()), since))
    } else if path == "/api/skills" {
        // Setup › Skills: the library's index and the decisions waiting (`skills::api_get`)
        send_json(crate::skills::api_get())
    } else if path == "/api/remote/host" {
        // Settings, Other computers: network access, the pairing code and the paired computers (remote_host.rs)
        send_json(crate::remote_host::api_get())
    } else if path == "/api/remote/asks" {
        // the computers asking to connect here: this page's, or a paired computer's for this one (`remote_host`)
        send_json(crate::remote_host::asks_waiting())
    } else if path == "/api/remote/machines" {
        // remote control: the computers this one paired with (`remote_client`)
        send_json(crate::remote_client::api_machines())
    } else if path == "/api/rag/status" {
        // Setup's knowledge index: the mode, `rag check` (for ?mode=, else the chosen one), the service, the setup step
        send_json(crate::rag::status(query(url, "mode").as_deref()))
    } else if let Some(r) = learning_get(path, url) {
        r
    } else {
        not_found()
    }
}

// learning loop routes
// The learning loop's `/api/learning/...` routes (docs/superpowers/specs/2026-12-02-learning-loop-design.md). Each
// task adds its own arms here, and nowhere else in this file.

/// `GET /api/learning/...`: None when the path is not one of them.
fn learning_get(path: &str, url: &str) -> Option<Reply> {
    Some(match path {
        // Settings › Knowledge › Learning and the vault choice: the learning settings with their defaults
        "/api/learning/settings" => {
            let mut v = paths::learning_settings();
            v["defaults"] = crate::learning::review::defaults();
            send_json(v)
        }
        // Settings › Knowledge › About you: the profile text and character count
        "/api/about-you" => {
            let text = crate::memory::read_about_you(&PATHS.home);
            let used = text.chars().count();
            send_json(json!({"text": text, "used": used, "cap": crate::agents::ABOUT_YOU_CAP}))
        }
        // Settings › Knowledge › Change history: the latest changes, newest first (`?limit=`, `?before=<entry id>`)
        "/api/learning/history" => {
            let limit = query(url, "limit").and_then(|n| n.parse::<u32>().ok()).unwrap_or(50).clamp(1, 500).to_string();
            let mut args = vec!["learn", "history", "--json", "--limit", &limit];
            let before = query(url, "before").filter(|b| learning_entry_id_ok(b));
            if let Some(b) = &before {
                args.extend(["--before", b.as_str()]);
            }
            send_json(match learning_cli(&args) {
                Some(Value::Array(mut v)) => {
                    // the chat each change was made in, by its name and AI while the chat is still there
                    for c in v.iter_mut() {
                        if let Some(a) = c["chat"].as_str().filter(|c| !c.is_empty()).and_then(crate::agents::get) {
                            c["chat_name"] = json!(a.name());
                            c["chat_ai"] = json!(crate::expert_ai::ai_name(&a.ai()));
                        }
                    }
                    json!({"ok": true, "changes": v})
                }
                _ => json!({"ok": false, "changes": [], "error": "The change history could not be read."}),
            })
        }
        // Settings › Knowledge › Skills cleanup: the skills Fridae made, counted by state, the stale and archived first
        "/api/skills/cleanup" => send_json(crate::skill_usage::summary()),
        // the Learned chip's "Ask me first" and Settings › Knowledge › Learning's "Waiting for your OK"
        "/api/learning/pending" => send_json(match learning_cli(&["learn", "pending", "--json"]) {
            Some(v @ Value::Array(_)) => json!({"ok": true, "items": v}),
            _ => json!({"ok": false, "items": [], "error": "What waits for your OK could not be read."}),
        }),
        // Persistent always-on server agents & durable task queue (strictly headless Linux only)
        "/api/server-agents" => {
            if !crate::web_ui::ENABLED_ON_THIS_BUILD {
                return Some(send_json(json!({"ok": true, "capable": false, "agents": []})));
            }
            send_json(crate::server_agents::list_json())
        }
        "/api/tasks" => {
            if !crate::web_ui::ENABLED_ON_THIS_BUILD {
                return Some(send_json(json!({"ok": true, "capable": false, "tasks": []})));
            }
            let agent = query(url, "agent_id");
            let state = query(url, "state");
            let project = query(url, "project");
            send_json(crate::task_queue::list_json(agent.as_deref(), state.as_deref(), project.as_deref()))
        }
        "/api/hooks" => {
            if !crate::web_ui::ENABLED_ON_THIS_BUILD {
                return Some(send_json(json!({"ok": true, "capable": false, "inbound": [], "outbound": [], "mcp_servers": [], "mcp_presets": [], "site_credentials": []})));
            }
            send_json(crate::server_hooks::list_json())
        }
        "/api/marketplace" => {
            let q = query(url, "q").map(|s| unescape(&s.replace('+', " ")));
            let cat = query(url, "category").map(|s| unescape(&s.replace('+', " ")));
            let refresh = matches!(query(url, "refresh").as_deref(), Some("1" | "true"));
            send_json(crate::skill_marketplace::catalog_json(q.as_deref(), cat.as_deref(), refresh))
        }
        // past-chat search (chat_index.rs): Command+K's "Search every chat", ranked as chat_search ranks
        "/api/chats/search" => {
            let q = unescape(&query(url, "q").unwrap_or_default().replace('+', " "));
            let limit = query(url, "limit").and_then(|n| n.parse::<usize>().ok()).unwrap_or(20).clamp(1, 50);
            send_json(past_chats(q.trim(), limit))
        }
        _ => return None,
    })
}

/// `GET /api/chats/search`: the chats whose words match, best first, each with its project's name and (the top one)
/// the matched message in full, as the page shows them.
fn past_chats(q: &str, limit: usize) -> Value {
    if q.chars().count() < 2 || q.chars().count() > 256 {
        return json!({"ok": true, "results": [], "some": false});
    }
    let (hits, some) = crate::chat_index::search(&crate::chat_index::Query { limit, ..crate::chat_index::Query::new(q) });
    let results: Vec<Value> = hits
        .iter()
        .map(|h| {
            let mut v = crate::chat_index::hit_json(h);
            v["projectName"] = json!(h.project.as_deref().map(|p| projects::describe(p)["name"].as_str().unwrap_or("").to_string()));
            // the top hit's whole message, for the row that opens to show more of it
            if let Some(m) = h.around.as_ref().and_then(|a| a.iter().find(|x| x["match"] == true)) {
                v["more"] = m["text"].clone();
            }
            v
        })
        .collect();
    let mut out = json!({"ok": true, "results": results, "some": some});
    if some {
        out["note"] = json!(crate::app_mcp::tools::chats::SOME_WORDS);
    }
    out
}

/// A ledger entry id as `rbxlearn` makes them (`<ms>-<hex>`): nothing else goes to the command line.
fn learning_entry_id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') && !id.starts_with('-')
}

/// What `rbx learn <args>` printed, as JSON (None when it failed or took over 20 seconds).
fn learning_cli(args: &[&str]) -> Option<Value> {
    let (out, _, ok) = crate::signin::run_limited(paths::cli(args), std::time::Duration::from_secs(20))?;
    if !ok {
        return None;
    }
    serde_json::from_str(out.trim()).ok()
}

/// The same, piping `input` on standard input (`rbx learn profile`).
fn learning_cli_fed(args: &[&str], input: &str) -> Option<Value> {
    let (out, _, ok) = crate::signin::run_fed(paths::cli(args), std::time::Duration::from_secs(20), Some(input.to_string()), "learning", &|| false)?;
    if !ok {
        return None;
    }
    serde_json::from_str(out.trim()).ok()
}

/// The chat a learning route names (`chat`, or `agent` as the other routes say it).
fn learning_chat(body: &Value) -> Option<std::sync::Arc<agents::Agent>> {
    body["chat"].as_str().or_else(|| body["agent"].as_str()).filter(|c| !c.is_empty()).and_then(agents::get)
}

/// A chip item's new status on its chat (`learned_item`), when the request names the chat and the review.
fn learning_item_put(body: &Value, item: &str, status: &str, extra: Value) {
    let review = body["review"].as_str().unwrap_or("");
    if let (Some(agent), false, false) = (learning_chat(body), review.is_empty(), item.is_empty()) {
        agent.put("learned_item", crate::learning::item_event(review, item, status, extra));
    }
}

/// `POST /api/learning/...`.
fn learning_post(path: &str, body: &Value) -> Reply {
    match path {
        // any of the learning settings, through the guarded write (`paths::set_learning_settings`)
        "/api/learning/settings" => send_json(paths::set_learning_settings(body)),
        // Settings › Memory › About you: save into unified memory (plus optional legacy CLI mirror)
        "/api/about-you" => {
            let text = body["text"].as_str().unwrap_or("");
            match crate::memory::write_about_you(text) {
                Ok(mem_res) => {
                    let payload = json!({"text": text}).to_string();
                    let _ = learning_cli_fed(&["learn", "profile", "--json"], &payload);
                    send_json(mem_res)
                }
                Err(why) => send_json(json!({"ok": false, "why": why, "error": why})),
            }
        }
        // Change history's Undo: `{id}` put back by the user, or `{ok: false, why: "Changed since"}` and left alone
        "/api/learning/undo" => {
            let id = body["id"].as_str().unwrap_or("");
            if !learning_entry_id_ok(id) {
                return send_json(json!({"ok": false, "why": "No such change"}));
            }
            send_json(learning_cli(&["learn", "undo", id, "--by", "user", "--json"]).unwrap_or_else(|| json!({"ok": false, "why": "The change could not be undone."})))
        }
        // Skills cleanup's buttons: `{action: "keep", key}` pins a skill, `{action: "restore", key}` brings an archived
        // one back into the library
        "/api/skills/cleanup" => {
            let key = body["key"].as_str().unwrap_or("");
            if key.is_empty() || key.len() > 600 || key.contains('\0') || key.split('/').any(|p| p == ".." || p.is_empty()) {
                return send_json(json!({"ok": false, "error": "No such skill."}));
            }
            send_json(match body["action"].as_str() {
                Some("keep") => crate::skill_usage::keep(key),
                Some("restore") => crate::skill_usage::restore(key),
                _ => json!({"ok": false, "error": "action must be keep or restore."}),
            })
        }
        // a question card's button (`ask_user`): `{chat, card, choice | text | skip}`, sent as the user's message
        "/api/chat/answer" => send_json(crate::app_mcp::tools::ask::answer(body)),
        // `/learn` typed alone (`{chat}`): a review now, or after the turn under way; `/learn <folder or URL>`
        // (`{chat, source, ...the message box's switches}`): a normal turn that saves one skill from the source
        "/api/learning/run" => {
            let Some(agent) = learning_chat(body) else { return send_json(json!({"ok": false, "error": "That chat is gone."})) };
            let source = body["source"].as_str().unwrap_or("").trim().to_string();
            if source.is_empty() {
                return send_json(crate::learning::ask_now(&agent));
            }
            if let Some(why) = agent.refuses_messages() {
                return send_json(json!({"ok": false, "error": why}));
            }
            match crate::learning::source_message(&source) {
                Err(why) => send_json(json!({"ok": false, "error": why})),
                Ok(text) => {
                    // the chat shows what was typed; the AI is sent the whole instruction (already shown: `Ask::shown`)
                    agent.put("user", json!({"text": format!("/learn {source}"), "from": "you"}));
                    crate::learning::source_started(&agent.id);
                    let ask = agents::Ask { shown: true, from: agents::Sender::You, ..build_ask(body) };
                    thread::spawn(move || agent.ask(&text, &ask));
                    send_json(json!({"ok": true, "now": true, "source": true}))
                }
            }
        }
        // the chip's or Settings' Save and Skip of what waits (`{id, action: save|skip, chat?, review?}`): the chat's
        // chip hears of it (`learned_item`)
        "/api/learning/decide" => {
            let (id, action) = (body["id"].as_str().unwrap_or(""), body["action"].as_str().unwrap_or(""));
            if !learning_entry_id_ok(id) || !matches!(action, "save" | "skip") {
                return send_json(json!({"ok": false, "why": "Nothing waits under that id."}));
            }
            let out = learning_cli(&["learn", "decide", id, action, "--json"]).unwrap_or_else(|| json!({"ok": false, "why": "It could not be saved."}));
            if out["ok"] == true {
                learning_item_put(body, id, out["status"].as_str().unwrap_or(if action == "save" { "saved" } else { "rejected" }), json!({"entry": out["entry"], "path": out["path"]}));
            }
            send_json(out)
        }
        // the chip's Undo (`{entry, chat?, review?, item?}`) and Redo (`{entry: the undo's entry, redo: true, ...}`):
        // `/api/learning/undo`'s putting back, and the chat's chip told of it; "Changed since" leaves the file alone
        "/api/learning/item-undo" => {
            let entry = body["entry"].as_str().unwrap_or("");
            if !learning_entry_id_ok(entry) {
                return send_json(json!({"ok": false, "why": "No such change"}));
            }
            let mut out = learning_cli(&["learn", "undo", entry, "--by", "user", "--json"]).unwrap_or_else(|| json!({"ok": false, "why": "The change could not be undone."}));
            if out["ok"] == true {
                // the undo's own line: what Redo puts back
                let undo = learning_cli(&["learn", "history", "--json", "--limit", "20"]).and_then(|h| h.as_array().and_then(|a| a.iter().find(|l| l["undoes"] == entry).map(|l| l["id"].clone()))).unwrap_or(Value::Null);
                out["undo"] = undo.clone();
                let item = body["item"].as_str().unwrap_or("").to_string();
                if body["redo"] == true {
                    learning_item_put(body, &item, "saved", json!({"entry": undo}));
                } else {
                    learning_item_put(body, &item, "undone", json!({"undo_entry": undo}));
                }
            }
            send_json(out)
        }
        _ => not_found(),
    }
}
// end of the learning loop routes

/// The message box's "@" list: `{files, notes}`. Files only for a project the app knows (never any folder a page
/// names), as paths inside it; notes as `{title, path, category}` from the Knowledge map.
fn mentions(project: &str) -> Value {
    let files = if !project.is_empty() && projects::known(project) { crate::codemap::files(project, crate::codemap::LIST_MOST) } else { Vec::new() };
    let graph = crate::knowledge_graph::graph();
    let notes: Vec<Value> = graph["notes"].as_array().into_iter().flatten().filter(|n| n["kind"] != "skill")
        .map(|n| json!({"title": n["title"], "path": n["path"], "category": n["category"]})).collect();
    json!({"files": files, "notes": notes})
}

/// Close the app and let the updater script swap the new version in.
fn restart_into_update() {
    agents::shut_down();
    if update::apply(true) {
        std::process::exit(0);
    }
}

fn build_ask(body: &Value) -> agents::Ask {
    let attachments: Vec<String> = body["attachments"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
    // Studio mode implies full auto and overnight's loop
    let studio = body["studio"].as_bool().unwrap_or(false);
    let overnight = studio || body["overnight"].as_bool().unwrap_or(false);
    agents::Ask {
        selftest: body["selftest"].as_bool().unwrap_or(false),
        gemini: body["gemini"].as_bool().unwrap_or(false),
        autopilot: body["autopilot"].as_bool().unwrap_or(false),
        overnight,
        full: overnight || body["full"].as_bool().unwrap_or(false),
        model: body["model"].as_str().map(str::to_string),
        effort: body["effort"].as_str().map(str::to_string),
        attachments,
        kickoff: body["kickoff"].as_str().map(str::to_string),
        studio,
        wake: false,
        app: body["app"].as_bool().unwrap_or(false),
        typed: None,
        resend: None,
        shown: false,
        silent: false,
        compact: None,
        steer: body["steer"].as_bool(),
        // what the page sends is the user's (an app-marked one is logged as the app's, `agents::sender_for`)
        from: agents::Sender::You,
    }
}

fn post(path: &str, body: Value) -> Reply {
    let text_of = |key: &str| body[key].as_str().unwrap_or("").to_string();
    let target = agents::get(&text_of("agent"));
    match path {
        "/api/send" => {
            // a chat that only mirrors one of Gemini's own helpers is never sent anything (`refuses_messages`)
            if let Some(why) = target.as_ref().and_then(|a| a.refuses_messages()) {
                return send_json(json!({"ok": false, "error": why}));
            }
            let req_id = body["client_request_id"].as_str();
            let agent_key = target.as_ref().map(|a| a.id.as_str()).unwrap_or("");
            send_json(crate::orchestrator::RECEIPTS.check_or_record(req_id, agent_key, "send", || {
                let text = text_of("text").trim().to_string();
                let ask = build_ask(&body);
                if let Some(agent) = target.clone().filter(|_| !text.is_empty() || !ask.attachments.is_empty()) {
                    let text = if text.is_empty() { "Look at what I attached.".to_string() } else { text };
                    let compact_first = body["compact_first"].as_bool().unwrap_or(false);
                    thread::spawn(move || {
                        let _standing_guard = if crate::server_agents::is_director_chat(&agent.id) {
                            crate::server_agents::try_acquire_standing_turn(&agent.id, "user")
                        } else {
                            None
                        };
                        if compact_first {
                            agent.compact_then_ask(&text, &ask);
                        } else {
                            agent.ask(&text, &ask);
                        }
                    });
                }
                json!({"ok": target.is_some()})
            }))
        }
        // Compact (the button beside the meter, or `/compact` typed alone): the chat's AI compacts its context
        "/api/compact" => match target {
            Some(a) => match a.compact("manual") {
                Ok(()) => send_json(json!({"ok": true})),
                Err(why) => send_json(json!({"ok": false, "error": why})),
            },
            None => send_json(json!({"ok": false, "error": "That chat is gone."})),
        },
        // Settings: "Compact idle chats" and "Compact after"
        "/api/compact-settings" => send_json(paths::set_compact_settings(&body)),
        "/api/notes-open" => send_json(json!({"ok": crate::notes::open(&text_of("scope"), &text_of("path"))})),
        "/api/knowledge-open" => send_json(crate::knowledge_graph::open(&text_of("path"))),
        // the changes view's "Revert this file" and its "Put it back" (turns.rs): in the chat's own project folder only,
        // and not while its AI is working there
        "/api/changes/revert" | "/api/changes/put-back" => {
            let chat = text_of("chat");
            crate::orchestrator::EFFECTS.await_pending(&chat);
            let live = agents::get(&chat);
            if live.as_ref().is_some_and(|a| a.busy()) {
                return send_json(json!({"ok": false, "error": "Wait until this chat has finished its turn."}));
            }
            let project = live.and_then(|a| a.project()).or_else(|| crate::turns::saved_project(&chat));
            if let Some(p) = project.as_deref() {
                let mut active: Vec<PathBuf> = agents::agents()
                    .into_iter()
                    .filter(|a| a.busy())
                    .filter_map(|a| a.project().map(PathBuf::from))
                    .collect();
                active.extend(crate::swarm::active_worktrees());
                if !crate::turns::is_restore_isolated(Path::new(p), &active) {
                    return send_json(json!({"ok": false, "error": "Wait until every chat or swarm worktree on this project has finished."}));
                }
            }
            if path == "/api/changes/put-back" {
                return send_json(crate::turns::put_back(project.as_deref(), &text_of("undo")));
            }
            let files: Vec<String> = [text_of("old"), text_of("path")].into_iter().filter(|p| !p.is_empty()).collect();
            send_json(crate::turns::revert(project.as_deref(), &text_of("before"), &text_of("after"), &files))
        }
        "/api/undo-night" => match target {
            Some(a) => send_json(a.undo_night(body["files_only"].as_bool().unwrap_or(false))),
            None => send_json(json!({"ok": false, "text": "That chat is gone."})),
        },
        "/api/usage" => {
            if crate::limits::stale(Duration::from_secs(60)) {
                crate::limits::wake_watch();
            }
            let since = body["since"].as_f64().unwrap_or(0.0);
            // the Learning tile: what Fridae learned and the reviewer's turns in the same days
            send_json(json!({"ok": true, "records": usage::since(since), "learning": usage::learning_summary(since)}))
        }
        "/api/stop" => {
            let req_id = body["client_request_id"].as_str();
            let agent_key = target.as_ref().map(|a| a.id.as_str()).unwrap_or("");
            send_json(crate::orchestrator::RECEIPTS.check_or_record(req_id, agent_key, "stop", || {
                if let Some(a) = target.clone() {
                    a.stop_with_helpers();
                    crate::studio_undo::pause_if_lead(&a); // Stop on a studio run's Lead pauses the run
                }
                json!({"ok": true})
            }))
        }
        "/api/new" => {
            let agent = agents::new_agent(body["ai"].as_str());
            let mut proj_json: Option<Value> = None;
            let mut account_num: Option<u8> = None;
            if let Some(a) = &agent {
                if let Some(proj) = body["project"].as_str().map(str::trim).filter(|p| !p.is_empty())
                    && let Ok(p) = projects::add(proj, body["kind"].as_str())
                {
                    if let Some(pp) = p["path"].as_str() {
                        a.set_project(pp);
                    }
                    proj_json = Some(p);
                }
                if let Some(acct) = body["account"].as_str().map(str::trim).filter(|s| !s.is_empty())
                    && let Ok(n) = a.pick_account(acct)
                {
                    account_num = Some(n);
                }
            }
            send_json(json!({"ok": agent.is_some(), "agent": agent.map(|a| a.id.clone()), "project": proj_json, "account": account_num}))
        }
        "/api/project" => {
            let path = text_of("path");
            let done = |r: Result<Value, String>| match r {
                Ok(p) => {
                    // a chat named in the request starts using the project straight away
                    let used = target
                        .as_ref()
                        .filter(|a| !agents::is_protected_standing_chat(&a.id))
                        .map(|a| a.set_project(p["path"].as_str().unwrap_or("")))
                        .unwrap_or(false);
                    send_json(json!({"ok": true, "project": p, "used": used}))
                }
                Err(e) => send_json(json!({"ok": false, "error": e})),
            };
            match text_of("action").as_str() {
                "create" => done(projects::create(&text_of("name"), body["parent"].as_str(), body["git"].as_bool().unwrap_or(false), body["kind"].as_str())),
                "add" | "use" => done(projects::add(&path, body["kind"].as_str())),
                "kind" => done(projects::set_kind(&path, &text_of("kind"))),
                "box" => done(projects::set_box(&path, &text_of("box"))),
                "icon" => done(projects::set_icon(
                    &path,
                    body.get("icon").and_then(Value::as_str),
                    body.get("color").and_then(Value::as_str),
                )),
                // the name Fridae shows; the folder keeps its own
                "rename" => done(projects::rename(&path, &text_of("name"))),
                "pick" => send_json(json!({"ok": true, "path": projects::pick_folder()})),
                "open" => send_json(json!({"ok": projects::open(&path, &text_of("what"))})),
                // the apps Open in... offers (VS Code, Cursor, Terminal): those installed here
                "apps" => send_json(json!({"ok": true, "apps": projects::open_with()})),
                "forget" => {
                    projects::forget(&path);
                    send_json(json!({"ok": true}))
                }
                // Delete in Project details: off the list, and with `trash` the folder to the Trash. Never while one of
                // its chats is working; its open chats close then, as when the user closes them (`agents::delete_project`).
                "delete" => match agents::delete_project(&path, body["trash"].as_bool().unwrap_or(false)) {
                    Ok(()) => send_json(json!({"ok": true})),
                    Err(e) => send_json(json!({"ok": false, "error": e})),
                },
                _ => send_json(json!({"ok": false, "error": "Unknown action."})),
            }
        }
        // Settings › Connections' Install, one AI at a time: its maker's own installer, in the background
        "/api/ais/install" => {
            let ask: Vec<String> = match &body["ais"] {
                Value::Array(l) => l.iter().filter_map(|v| v.as_str().map(String::from)).collect(),
                v => v.as_str().map(|s| vec![s.to_string()]).unwrap_or_default(),
            };
            send_json(crate::ai_install::start(&ask))
        }
        "/api/plugin" => match text_of("action").as_str() {
            "install" => match plugin::install() {
                Ok(path) => send_json(json!({"ok": true, "path": path, "plugin": plugin::status()})),
                Err(e) => send_json(json!({"ok": false, "error": e})),
            },
            "remove" => send_json(json!({"ok": plugin::remove(), "plugin": plugin::status()})),
            "revert" => match target.as_ref().map(|a| a.turn_started()).filter(|t| *t > 0.0) {
                Some(since) if target.as_ref().is_some_and(|a| !a.busy()) => send_json(plugin::revert(since)),
                Some(_) => send_json(json!({"ok": false, "text": "Stop the agent first, then undo."})),
                None => send_json(json!({"ok": false, "text": "This chat has not done anything in this session."})),
            },
            _ => send_json(json!({"ok": false})),
        },
        // the model and effort picked for a chat in the window (`Agent::set_pick`)
        "/api/chat-model" => match &target {
            Some(agent) => {
                agent.set_pick(body["model"].as_str(), body["effort"].as_str());
                send_json(json!({"ok": true}))
            }
            None => send_json(json!({"ok": false, "error": "That chat is gone."})),
        },
        // which of its AI's accounts a chat runs on, picked by hand ("" the user's own, else an added account's folder
        // name): from the chat's next message on
        "/api/chat-account" => match &target {
            Some(agent) => match agent.pick_account(&text_of("account")) {
                Ok(n) => send_json(json!({"ok": true, "account": n})),
                Err(e) => send_json(json!({"ok": false, "error": e})),
            },
            None => send_json(json!({"ok": false, "error": "That chat is gone."})),
        },
        "/api/ai" => {
            // with a chat named: that chat's AI (a started chat carries on with the other AI, handed the chat so far);
            // without: the one new chats start on
            let choice = text_of("choice");
            match &target {
                Some(agent) => match agent.switch_ai(&choice) {
                    Ok(switched) => send_json(json!({"ok": true, "switched": switched})),
                    Err(e) => send_json(json!({"ok": false, "error": e})),
                },
                None if !text_of("agent").is_empty() => send_json(json!({"ok": false, "error": "That chat is gone."})),
                None if paths::AIS.contains(&choice.as_str()) => {
                    paths::update_config(|cfg| cfg.insert("chat_ai".into(), json!(choice)));
                    send_json(json!({"ok": true}))
                }
                None => send_json(json!({"ok": false})),
            }
        }
        // a second account for an AI (Setup, Connections): Add makes the app's folder for it and starts the tool's
        // sign-in there; Remove deletes that folder. Only from a page: the setting is guarded, so no AI changes it
        // through the settings file, and the AIs' toolbox (/mcp) has no way here. A paired computer's page may press
        // both, through /m/<this one>/ (remote_host lets it): it is the user's own computer, which the user allowed
        // when pairing, and Add and Remove take only the AIs and folder names `accounts` makes.
        "/api/accounts" => {
            let (ai, name) = (text_of("ai"), text_of("name"));
            match text_of("action").as_str() {
                // another account: its folder, last in the AI's list, and the tool's sign-in started for it;
                // `elsewhere`: pressed on another computer's page, so the sign-in is the link way (`signin::link_way`)
                "add" => send_json(crate::signin::add_account(&ai, body["elsewhere"] == true)),
                "remove" if crate::accounts::folder_of(&ai, &name).is_some() => {
                    // nothing is left running in the folder that is about to go: a waiting sign-in, a turn on that
                    // account, a process kept for one
                    crate::signin::forget(&crate::accounts::id_of(&ai, &name));
                    agents::account_removed(&ai, &name);
                    // (its folder could not be deleted: said, with its place)
                    let left = crate::accounts::remove(&ai, &name);
                    send_json(json!({"ok": true, "left": left.map(|d| d.display().to_string())}))
                }
                _ => send_json(json!({"ok": false})),
            }
        }
        // the user's own sign-in to Claude Code, Cursor, Gemini or ChatGPT: start the tool's sign-in, end one that waits,
        // ask the tool again who is signed in, or sign out (Remove on the user's own account, asked first by the page)
        "/api/signin" => {
            let ai = text_of("ai");
            match text_of("action").as_str() {
                // `sure`: pressed again on the line that says what a new sign-in does to one that is there;
                // `elsewhere`: pressed on another computer's page (through /m/<this one>/), so the tool prints a
                // link for that page to open instead of opening a browser here
                "login" => {
                    crate::limits::wake_watch();
                    send_json(crate::signin::login_start(&ai, body["sure"] == true, body["elsewhere"] == true))
                }
                // what the user pasted from the sign-in's page, for the tool that waits for it (the link way)
                "paste" => {
                    crate::limits::wake_watch();
                    send_json(crate::signin::login_paste(&ai, &text_of("text")))
                }
                "logout" => { crate::limits::wake_watch(); send_json(crate::signin::logout(&ai)) }
                "cancel" => {
                    crate::signin::login_cancel(&ai);
                    send_json(crate::signin::login_state(&ai))
                }
                "check" => {
                    crate::signin::check(&ai, true);
                    crate::limits::wake_watch();
                    send_json(crate::signin::login_state(&ai))
                }
                _ => send_json(crate::signin::login_state(&ai)),
            }
        }
        // Setup > Connections: Fridae's own OpenCode sign-in (OpenCode's device sign-in, approved in the browser)
        "/api/opencode" => match text_of("action").as_str() {
            "login" => send_json(opencode::login_start()),
            "open" => send_json(json!({"ok": opencode::login_open()})),
            "cancel" => {
                opencode::login_cancel();
                send_json(opencode::login_state())
            }
            // the model picked in the menu under the message box: remembered for every OpenCode chat and expert
            "model" => match opencode::remember_pick(&text_of("model")) {
                Ok(()) => send_json(json!({"ok": true})),
                Err(why) => send_json(json!({"ok": false, "error": why})),
            },
            _ => send_json(opencode::login_state()),
        },
        // Setup > Connections > GitHub, and Project details' Put on GitHub and Push now (github.rs)
        p if p.starts_with("/api/github/") => send_json(crate::github::post(p, &body)),
        "/api/rename" => {
            if target.as_ref().is_some_and(|a| agents::is_protected_standing_chat(&a.id)) {
                send_json(json!({"ok": false, "error": "Director's standing chat cannot be renamed."}))
            } else {
                send_json(json!({"ok": target.as_ref().is_some_and(|a| a.rename(&text_of("name")))}))
            }
        }
        // /btw: a side question, answered aside (`Agent::btw`)
        "/api/btw" => send_json(match target.as_ref().and_then(|a| a.refuses_messages()) {
            Some(why) => json!({"ok": false, "error": why}),
            None => match target.as_ref().and_then(|a| a.btw(&text_of("question"))) { Some(bid) => json!({"ok": true, "bid": bid}), None => json!({"ok": false}) },
        }),
        // "Send now" on a waiting message (`Agent::send_now`)
        "/api/send-now" => send_json(json!({"ok": target.as_ref().is_some_and(|a| a.send_now(&text_of("qid")))})),
        "/api/unqueue" => send_json(json!({"ok": target.as_ref().is_some_and(|a| a.unqueue(&text_of("qid")))})),
        // the toolbox's Allow/Don't card, answered by the user's press (never by an agent), and the theme the
        // window shows, for the toolbox's theme_read
        "/api/app-card" => send_json(json!({"ok": crate::app_mcp::card::answer(&text_of("agent"), &text_of("card"), text_of("answer") == "allow")})),
        "/api/theme-now" => send_json(crate::app_mcp::events::report_theme(&body)),
        "/api/user-theme" => send_json(crate::user_theme::handle_post(&body)),
        "/api/board" => {
            // with an action, the user changes the board; without, it is read
            let project = text_of("path");
            if project.is_empty() || !paths::on_local_disk(&project) || !projects::known(&project) {
                send_json(json!({"ok": false, "cards": [], "error": "Unknown project."}))
            } else if body["action"].is_string() {
                send_json(board::act(&project, &body))
            } else {
                send_json(board::get(&project))
            }
        }
        "/api/swarm" => send_json(crate::swarm::api_post(&body)),
        "/api/memory" => send_json(crate::memory::api_post(&body)),
        "/api/memory/sync" => send_json(crate::memory::sync::handle_sync_post(&body)),
        // Setup › Skills, on the user's click only: decide one, accept all recommendations, or import now
        "/api/skills" => send_json(crate::skills::api_post(&body)),
        "/api/experts" => {
            // Setup > Experts: with an expert, save its row (AI "" or "lead" for Same as the Lead); always the listing
            if body["expert"].is_string() {
                if let Err(e) = expert_ai::set_entry(&text_of("expert"), &text_of("ai"), &text_of("model")) {
                    return send_json(json!({"ok": false, "error": e}));
                }
            }
            // Setup's "The Lead may pick an AI for a job"
            if let Some(on) = body["lead_may_pick"].as_bool() {
                paths::update_config(|cfg| cfg.insert(expert_ai::LEAD_PICKS.into(), json!(on)));
            }
            send_json(json!({"ok": true, "list": expert_ai::listing()}))
        }
        "/api/commands" => {
            // programs agents may run without asking: allowed from a "blocked" card in a chat, or removed in Setup
            let names: Vec<String> = body["names"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
            send_json(json!({"ok": true, "commands": paths::set_allowed(&names, body["allow"].as_bool().unwrap_or(false))}))
        }
        "/api/settings-start" => {
            // the start-up line about settings put back: take the file's instead, or close it
            send_json(json!({"ok": paths::answer_start_note(body["take_file"].as_bool().unwrap_or(false))}))
        }
        "/api/run-once" => {
            // a command a chat's card showed as not approved, which the user said may run one time in that chat
            send_json(json!({"ok": opencode::approve_once(&text_of("agent"), &text_of("command"))}))
        }
        "/api/git" => send_json(projects::git(&text_of("path"), &text_of("action"), &body)),
        "/api/pick-files" => send_json(json!({"paths": promo::pick_files(&text_of("kind"))})),
        "/api/promo" => send_json(promo::act(&body)),
        "/api/promo-engine" => send_json(promo::engine(&body)),
        "/api/promo-start" => send_json(promo_tab::start(&body)),
        "/api/promo-styles" => send_json(promo_tab::styles()),
        "/api/review" => send_json(studio_run::review(&body)),
        "/api/studio-run" => send_json(studio_run::studio_run(&body)),
        "/api/copy" => send_json(json!({"ok": textures::set_clipboard_text(&text_of("text"))})),
        "/api/texture" => {
            let rid = paths::base_name(&text_of("id"));
            let Some(req) = textures::find(&rid) else { return send_json(json!({"ok": false})) };
            let prompt = req["prompt"].as_str().unwrap_or("");
            match text_of("action").as_str() {
                "open" => {
                    let copied = textures::set_clipboard_text(prompt);
                    // developer aid: FRIDAE_GEMINI_URL points the button at a test page
                    let page = std::env::var("FRIDAE_GEMINI_URL").unwrap_or_else(|_| "https://gemini.google.com/app".to_string());
                    let opened = crate::paths::open_that(page).is_ok();
                    if copied && opened {
                        textures::paste_into_gemini();
                    }
                    send_json(json!({"ok": true, "copied": copied}))
                }
                "copy" => send_json(json!({"ok": textures::set_clipboard_text(prompt)})),
                "skip" => send_json(json!({"ok": textures::skip(&rid)})),
                "image" => {
                    let img = attach::decode(&text_of("data")).and_then(|raw| image::load_from_memory(&raw).ok());
                    send_json(json!({"ok": img.map(|i| textures::fulfil(&rid, &i)).unwrap_or(false)}))
                }
                _ => send_json(json!({"ok": false})),
            }
        }
        "/api/update" => {
            match text_of("action").as_str() {
                "check" => {
                    thread::spawn(|| update::run(Some(true)));
                }
                "auto" => update::set_auto(body["value"].as_bool().unwrap_or(false)),
                // a copy that cannot install the new version itself (a Mac): the release's page, to download it there
                "page" => {
                    update::open_page();
                }
                "install" if update::ready() => {
                    thread::spawn(restart_into_update);
                }
                _ => {}
            }
            send_json(json!({"ok": true, "update": update::state()}))
        }
        "/api/open-chat" => {
            let agent = agents::open_chat(&text_of("id"));
            let snapshot = agent.as_ref().map(|a| a.snapshot());
            send_json(json!({"ok": agent.is_some(), "agent": agent.map(|a| a.id.clone()), "snapshot": snapshot}))
        }
        "/api/delete-chat" => {
            // deleting has to be meant: the request must carry the word the user typed to unlock it
            let ok = text_of("confirm").trim().eq_ignore_ascii_case("delete") && agents::delete_chat(&text_of("id"));
            send_json(json!({"ok": ok}))
        }
        // a project's files copied to another of the user's computers, when a chat moves there (project_copy.rs)
        "/api/project-copy" => send_json(crate::project_copy::api(&body)),
        "/api/restore-chat" => send_json(json!({"ok": agents::restore_chat(&text_of("id"))})),
        // the sidebar's Pin to top and Archive (agents.rs `set_pinned`, `archive_chat`); Put back undoes Archive
        "/api/chat-pin" => send_json(json!({"ok": agents::set_pinned(&text_of("id"), body["on"].as_bool().unwrap_or(true))})),
        // the sidebar's move of a chat to another project of the same computer, by drag or its menu ("" No project)
        "/api/chat-project" => send_json(match agents::move_chat_project(&text_of("id"), &text_of("project")) {
            Ok(moved) => json!({"ok": true, "moved": moved, "project": if text_of("project").trim().is_empty() { json!({"path": ""}) } else { projects::describe(text_of("project").trim()) }}),
            Err(e) => json!({"ok": false, "error": e}),
        }),
        "/api/chat-archive" => send_json(match text_of("action").as_str() {
            "put_back" => json!({"ok": agents::unarchive_chat(&text_of("id"))}),
            _ => match agents::archive_chat(&text_of("id")) {
                Ok(()) => json!({"ok": true}),
                Err(e) => json!({"ok": false, "error": e}),
            },
        }),
        // moving a chat to another of the user's computers, which the page drives (ui/src/remote/move.ts): "hold" (it
        // moves once its reply is over), "out" (the chat as it goes), "in" (on the computer it goes to) and "away"
        // (it is there now: it closes here)
        "/api/chat-move" => {
            let (id, mv) = (text_of("agent"), text_of("move"));
            let answer = match text_of("action").as_str() {
                "check" => Ok(agents::move_check(&text_of("ai"))),
                "hold" => agents::hold_for_move(&id, body["on"].as_bool().unwrap_or(false), &mv).map(|()| json!({})),
                "out" => agents::move_out(&id, &mv).map(|mut chat| {
                    // (so the AI is told where its chat came from)
                    chat["from"] = crate::remote_common::identity()["name"].clone();
                    json!({"chat": chat})
                }),
                "in" => agents::move_in(&body["chat"], body["project"].as_str(), crate::remote_common::identity()["name"].as_str().unwrap_or(""), &mv).map(|agent| json!({"agent": agent})),
                "away" => agents::moved_away(&id, &mv).map(|()| json!({})),
                _ => Err("Unknown action.".to_string()),
            };
            send_json(match answer {
                Ok(mut v) => {
                    v["ok"] = json!(true);
                    v
                }
                Err(e) => json!({"ok": false, "error": e}),
            })
        }
        "/api/attach" => match attach::save_attachment(&text_of("data"), body["filename"].as_str()) {
            Some(mut got) => {
                got["ok"] = json!(true);
                got["url"] = json!(format!("/att/{}", got["name"].as_str().unwrap_or("")));
                send_json(got)
            }
            None => send_json(json!({"ok": false, "url": null})),
        },
        "/api/env-keys" => {
            let on = body["on"].as_bool().unwrap_or(false);
            paths::update_config(|cfg| cfg.insert("use_env_keys".into(), json!(on)));
            send_json(json!({"ok": true, "env_keys": paths::env_keys_on()}))
        }
        "/api/gemini" => {
            paths::update_config(|cfg| {
                if !body["use_api"].is_null() {
                    cfg.insert("gemini_use_api".into(), json!(body["use_api"].as_bool().unwrap_or(false)));
                }
                // "Agents may generate images with Gemini": on unless switched off
                if let Some(on) = body["images"].as_bool() {
                    cfg.insert("gemini_images".into(), json!(on));
                }
                if let Some(key) = body.get("key") {
                    match key.as_str().map(str::trim).filter(|k| !k.is_empty()) {
                        Some(k) => cfg.insert("gemini_key".into(), json!(k)),
                        None => cfg.remove("gemini_key"),
                    };
                }
            });
            send_json(json!({"ok": true, "gemini": !paths::gemini_key().is_empty()}))
        }
        // Settings: desktop alerts when a chat finishes or needs the user (alerts.rs), and one to see what they look like
        "/api/alerts" => send_json(crate::alerts::set(&body)),
        "/api/background-mode" => send_json(paths::set_background_mode(&body)),
        "/api/autonomous-agents" => send_json(paths::set_autonomous_agents(&body)),
        // the welcome card was finished or skipped; Settings › About copies the diagnostic report (server/diag.rs)
        "/api/first-run" => send_json(first_run::finish()),
        "/api/diagnostic" => send_json(diag::report()),
        "/api/alert-test" => {
            let chat = target.as_ref().map(|a| a.id.clone()).or_else(|| agents::agents().first().map(|a| a.id.clone())).unwrap_or_default();
            send_json(crate::alerts::test(&chat))
        }
        "/api/strong-lead" => {
            // "Keep the Lead on a strong model": on unless switched off
            if let Some(on) = body["on"].as_bool() {
                paths::update_config(|cfg| {
                    cfg.insert(crate::swarm::STRONG_LEAD_KEY.into(), json!(on));
                });
            }
            send_json(json!({"ok": true, "strong_lead": paths::strong_lead_on()}))
        }
        // Settings, Other computers: the user's presses only (network access is a guarded setting)
        "/api/remote/host" => send_json(crate::remote_host::api_post(&body)),
        // Allow or Don't allow a computer that asks to connect here (the page, or a paired computer's page)
        "/api/remote/answer" => send_json(crate::remote_host::answer_asker(&body)),
        // Setup's knowledge index (`rag`): the mode (a guarded setting), a setup step, a test query, a rebuild
        "/api/rag/mode" => send_json(crate::rag::choose(&body)),
        "/api/rag/setup" => send_json(crate::rag::setup(&body)),
        "/api/rag/test" => send_json(crate::rag::test_query(&body)),
        "/api/rag/rebuild" => send_json(crate::rag::rebuild()),
        // Settings › Knowledge › About you, Skills cleanup, etc.
        "/api/routines" => send_json(crate::routines::api_post(&body)),
        "/api/agy-fast" => send_json(match text_of("action").as_str() {
            "toggle" => crate::agy_fast::set_enabled(body["enabled"].as_bool().unwrap_or(true)),
            "check" => crate::agy_fast::check_live(),
            "install_cli" => crate::agy_fast::install_cli_plugin(),
            "remove_cli" => crate::agy_fast::remove_cli_plugin(),
            _ => crate::agy_fast::status(),
        }),
        p if p.starts_with("/api/learning/") || p == "/api/about-you" || p == "/api/skills/cleanup" || p == "/api/chat/answer" => learning_post(p, &body),
        "/api/remote/discover" | "/api/remote/pair" | "/api/remote/ask" | "/api/remote/ask-wait" | "/api/remote/forget" => send_json(crate::remote_client::api_post(path, &body)),
        "/api/remove" => {
            if let Some(a) = target {
                if agents::is_protected_standing_chat(&a.id) {
                    return send_json(json!({"ok": false, "error": "Director's permanent conversation stays open. Use Clear conversation to reset it."}));
                }
                agents::remove_agent(&a.id);
            }
            send_json(json!({"ok": true}))
        }
        "/api/setup" => {
            thread::spawn(agents::run_setup);
            send_json(json!({"ok": true}))
        }
        "/api/connect" => send_json(json!({"text": agents::connect_other_agents()})),
        // a sign-in started on another computer prints a link: the page opens it in this computer's browser (the
        // AIs' own sign-in pages only, `signin::sign_in_link`), never in the app's own window
        "/api/open-link" => {
            let url = text_of("url");
            if web_state().is_some() || crate::web_ui::ENABLED_ON_THIS_BUILD {
                if crate::signin::sign_in_link(&url) {
                    send_json(json!({"ok": false, "headless": true}))
                } else {
                    send_json(json!({"ok": false}))
                }
            } else {
                send_json(json!({"ok": crate::signin::open_link(&url)}))
            }
        }
        // a link in an AI's words (ui/src/chat/md.ts): a web page opens in this computer's browser, and a file or
        // folder is shown in Finder or Explorer (shown, never opened or run)
        "/api/open-url" => {
            if web_state().is_some() || crate::web_ui::ENABLED_ON_THIS_BUILD {
                send_json(json!({"ok": false, "headless": true}))
            } else {
                send_json(json!({"ok": web_link(&text_of("url")) && crate::paths::open_that(text_of("url")).is_ok()}))
            }
        }
        // a chat's own controls (ui/src/chat/Rows.tsx): Edit and resend and Retry take the chat back to one of its
        // messages (`Agent::rewind` or atomic `Agent::rewind_and_send` when `resend_text` is sent).
        "/api/rewind" => match (target, body["n"].as_u64()) {
            (Some(a), Some(n)) => {
                let req_id = body["client_request_id"].as_str();
                let was = text_of("text");
                if let Some(resend) = body["resend_text"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string) {
                    let ask = build_ask(&body);
                    send_json(crate::orchestrator::RECEIPTS.check_or_record(req_id, &a.id, "rewind_send", || {
                        match a.rewind_and_send(n as usize, &was, &resend, &ask) {
                            Ok(()) => json!({"ok": true}),
                            Err(e) => json!({"ok": false, "error": e}),
                        }
                    }))
                } else {
                    send_json(crate::orchestrator::RECEIPTS.check_or_record(req_id, &a.id, "rewind", || {
                        match a.rewind(n as usize, &was) {
                            Ok(()) => json!({"ok": true}),
                            Err(e) => json!({"ok": false, "error": e}),
                        }
                    }))
                }
            }
            _ => send_json(json!({"ok": false, "error": "That chat is gone."})),
        },
        // Fork chat from here: a new chat with the conversation up to that point (`Agent::fork`)
        "/api/fork" => match target {
            Some(a) => {
                let req_id = body["client_request_id"].as_str();
                let upto = body["upto"].as_u64().unwrap_or(u64::MAX) as usize;
                send_json(crate::orchestrator::RECEIPTS.check_or_record(req_id, &a.id, "fork", || {
                    match a.fork(upto) {
                        Ok(chat) => json!({"ok": true, "agent": chat.id}),
                        Err(e) => json!({"ok": false, "error": e}),
                    }
                }))
            }
            None => send_json(json!({"ok": false, "error": "That chat is gone."})),
        },
        // Export chat: the conversation as a Markdown file in the Downloads folder, shown in Finder or Explorer
        "/api/export-chat" => match target {
            Some(a) => {
                let home = crate::paths::home_dir();
                let downloads = home.join("Downloads");
                let dir = if downloads.is_dir() { downloads } else { home };
                match a.export_markdown(&dir) {
                    Ok(file) => {
                        let path = file.display().to_string();
                        crate::promo::reveal_path(&path);
                        send_json(json!({"ok": true, "path": path}))
                    }
                    Err(e) => send_json(json!({"ok": false, "error": e})),
                }
            }
            None => send_json(json!({"ok": false, "error": "That chat is gone."})),
        },
        "/api/reveal" => {
            let p = text_of("path");
            send_json(json!({"ok": may_reveal(&p) && crate::promo::reveal_path(&p)}))
        }
        "/api/server-agents" => {
            if !crate::web_ui::ENABLED_ON_THIS_BUILD {
                return send_json(json!({"ok": false, "capable": false, "error": "Always-on agents run only on a headless Linux server (fridae-headless)."}));
            }
            if body["action"].as_str() == Some("director_chat") {
                let ag = match crate::server_agents::ensure_director() {
                    Ok(ag) => ag,
                    Err(err) => return send_json(json!({"ok": false, "error": err})),
                };
                let Some(chat) = crate::server_agents::ensure_standing_chat(&ag.id) else {
                    return send_json(json!({"ok": false, "error": "All agent slots are busy right now."}));
                };
                let latest = crate::server_agents::get(&ag.id).unwrap_or(ag);
                return send_json(json!({"ok": true, "chat_id": chat.id, "agent": latest.to_json(), "snapshot": chat.snapshot()}));
            }
            if body["action"].as_str() == Some("director_clear") {
                let ag = match crate::server_agents::ensure_director() {
                    Ok(ag) => ag,
                    Err(err) => return send_json(json!({"ok": false, "error": err})),
                };
                let Some(chat) = crate::server_agents::ensure_standing_chat(&ag.id) else {
                    return send_json(json!({"ok": false, "error": "Director chat is not available."}));
                };
                if let Err(err) = agents::clear_chat(&chat.id) {
                    return send_json(json!({"ok": false, "error": err}));
                }
                let latest = crate::server_agents::get(&ag.id).unwrap_or(ag);
                return send_json(json!({"ok": true, "chat_id": chat.id, "agent": latest.to_json(), "snapshot": chat.snapshot()}));
            }
            if body["action"].as_str() == Some("director_mention") {
                let req_id = body["client_request_id"].as_str();
                return send_json(crate::orchestrator::RECEIPTS.check_or_record(req_id, "director", "director_mention", || {
                    let msg = text_of("message").trim().to_string();
                    if msg.is_empty() {
                        return json!({"ok": false, "error": "Enter a request after @director."});
                    }
                    let ag = match crate::server_agents::ensure_director() {
                        Ok(ag) => ag,
                        Err(err) => return json!({"ok": false, "error": err}),
                    };
                    let Some(chat) = crate::server_agents::ensure_standing_chat(&ag.id) else {
                        return json!({"ok": false, "error": "All agent slots are busy right now."});
                    };
                    let prompt = crate::server_agents::format_director_mention_prompt(
                        &msg,
                        &text_of("source_chat_title"),
                        &text_of("source_chat_id"),
                        &text_of("source_project_name"),
                        &text_of("source_project"),
                        &text_of("source_machine"),
                        &text_of("transcript"),
                    );
                    let ask = agents::Ask {
                        full: ag.full_auto,
                        model: ag.model.clone(),
                        effort: ag.effort.clone(),
                        from: agents::Sender::You,
                        ..Default::default()
                    };
                    let run_chat = chat.clone();
                    let target_ai = ag.ai.clone();
                    let target_model = ag.model.clone();
                    thread::spawn(move || {
                        let Some(_standing_guard) = crate::server_agents::acquire_standing_turn(&run_chat.id, "user") else {
                            return;
                        };
                        while run_chat.busy() && !crate::agents::shutting() {
                            thread::sleep(Duration::from_millis(200));
                        }
                        if let Some(ref ai) = target_ai {
                            let _ = run_chat.switch_ai(ai);
                        }
                        run_chat.set_pinned_model(target_model);
                        run_chat.ask(&prompt, &ask);
                    });
                    let latest = crate::server_agents::get(&ag.id).unwrap_or(ag);
                    json!({"ok": true, "chat_id": chat.id, "agent": latest.to_json()})
                }));
            }
            if body["action"].as_str() == Some("chat_open") {
                let id = text_of("id");
                let Some(ag) = crate::server_agents::get(&id) else {
                    return send_json(json!({"ok": false, "error": "That agent was not found."}));
                };
                let Some(chat) = crate::server_agents::ensure_standing_chat(&ag.id) else {
                    return send_json(json!({"ok": false, "error": "All agent slots are busy right now."}));
                };
                let latest = crate::server_agents::get(&ag.id).unwrap_or(ag);
                return send_json(json!({"ok": true, "chat_id": chat.id, "agent": latest.to_json(), "snapshot": chat.snapshot()}));
            }
            if body["action"].as_str() == Some("chat_new") {
                let id = text_of("id");
                let Some(ag) = crate::server_agents::get(&id) else {
                    return send_json(json!({"ok": false, "error": "That agent was not found."}));
                };
                let title = body["title"].as_str();
                let Some(chat) = crate::server_agents::create_agent_chat(&ag.id, title) else {
                    return send_json(json!({"ok": false, "error": "All agent slots are busy right now."}));
                };
                let latest = crate::server_agents::get(&ag.id).unwrap_or(ag);
                return send_json(json!({"ok": true, "chat_id": chat.id, "agent": latest.to_json(), "snapshot": chat.snapshot()}));
            }
            let res = crate::server_agents::handle_post(&body);
            if res["ok"] == true {
                crate::task_queue::wake_dispatcher();
            }
            send_json(res)
        }
        "/api/tasks" => {
            if !crate::web_ui::ENABLED_ON_THIS_BUILD {
                return send_json(json!({"ok": false, "capable": false, "error": "Always-on server task queues run only on a headless Linux server (fridae-headless)."}));
            }
            let res = crate::task_queue::handle_post(&body);
            if res["ok"] == true {
                crate::task_queue::wake_dispatcher();
                crate::agents::BUS.put("tasks_changed", json!({}));
            }
            send_json(res)
        }
        "/api/hooks" => {
            if !crate::web_ui::ENABLED_ON_THIS_BUILD {
                return send_json(json!({"ok": false, "capable": false, "error": "Server integrations run only on a headless Linux server (fridae-headless)."}));
            }
            send_json(crate::server_hooks::handle_post(&body))
        }
        "/api/marketplace" => send_json(crate::skill_marketplace::handle_post(&body)),
        "/api/learning/synthesize" => {
            static SYNTH_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if SYNTH_BUSY.swap(true, std::sync::atomic::Ordering::SeqCst) {
                return send_json(json!({"ok": false, "error": "Pattern synthesis is already running."}));
            }
            let _guard = paths::Lowers(&SYNTH_BUSY);
            let agent_id = body["agent_id"].as_str().map(str::trim).filter(|s| !s.is_empty());
            let ag = agent_id.and_then(crate::server_agents::get);
            let about = crate::memory::read_about_you(&PATHS.home);
            let hist = crate::learning::synthesis::read_change_history_tail(80);
            let mut recent_notes = Vec::new();
            if let Ok(rd) = fs::read_dir(crate::notes::all_dir(&PATHS.home)) {
                for e in rd.flatten().take(12) {
                    if e.path().extension().is_some_and(|x| x == "md")
                        && let Ok(t) = fs::read_to_string(e.path())
                    {
                        recent_notes.push(t.chars().take(400).collect::<String>());
                    }
                }
            }
            let reflections = ag.as_ref().map(|a| a.reflections.clone()).unwrap_or_default();
            let prompt = crate::learning::synthesis::build_synthesis_prompt(
                &about,
                &hist,
                &recent_notes,
                ag.as_ref().map(|a| a.name.as_str()),
                &reflections,
            );
            let base = crate::agents::Writer {
                ai: paths::default_ai(),
                account: 1,
                account_name: None,
                model: None,
                session: None,
                folder: None,
            };
            let Some(writer) = crate::learning::review::reviewer_writer(&base) else {
                return send_json(json!({"ok": false, "error": "No reviewer model is configured for synthesis."}));
            };
            match crate::learning::review::ask_fast(&writer, &prompt, Duration::from_secs(45)) {
                Ok((raw, used)) => {
                    crate::usage::record_tagged(&writer.ai, (writer.account, writer.account_name.as_deref()), "", None, &used, None, Some("synthesis"));
                    let candidates = crate::learning::synthesis::validate_patterns(&raw);
                    let patterns: Vec<Value> = candidates.iter().map(|c| c.to_json()).collect();
                    send_json(json!({"ok": true, "patterns": patterns}))
                }
                Err(e) => send_json(json!({"ok": false, "error": format!("Synthesis did not finish: {e}")})),
            }
        }
        "/api/open" => {
            let _ = fs::create_dir_all(&PATHS.work);
            if web_state().is_some() || crate::web_ui::ENABLED_ON_THIS_BUILD {
                send_json(json!({"ok": false, "headless": true, "path": PATHS.work.display().to_string()}))
            } else {
                let _ = crate::paths::open_that(&PATHS.work);
                send_json(json!({"ok": true}))
            }
        }
        _ => not_found(),
    }
}

/// A web page's address, as `/api/open-url` opens: `http:` or `https:` with a host, nothing that could be read as a
/// command or a file.
/// Whether `/api/reveal` may show `path`: a file or folder on this computer's own disks (looked at before anything
/// touches it, `paths::on_local_disk`) that is there and, links followed, inside the user's home, a known project or
/// one of the app's own folders. Anything else is not even looked up, so the page can't ask what exists elsewhere.
fn may_reveal(path: &str) -> bool {
    may_reveal_in(path, &reveal_roots())
}

fn reveal_roots() -> Vec<PathBuf> {
    let mut roots = vec![crate::paths::home_dir(), PATHS.home.clone(), PATHS.work.clone(), crate::paths::private_dir()];
    roots.extend(crate::projects::saved_paths().into_iter().filter(|p| crate::paths::on_local_disk(p)).map(PathBuf::from));
    roots
}

fn may_reveal_in(path: &str, roots: &[PathBuf]) -> bool {
    if !crate::paths::on_local_disk(path) {
        return false;
    }
    let Ok(real) = Path::new(path).canonicalize() else { return false };
    roots.iter().filter(|r| !r.as_os_str().is_empty()).filter_map(|r| r.canonicalize().ok()).any(|r| real.starts_with(r))
}

fn web_link(url: &str) -> bool {
    let u = url.trim();
    let rest = u.strip_prefix("https://").or_else(|| u.strip_prefix("http://"));
    u.len() < 4096 && u == url && rest.is_some_and(|r| !r.is_empty() && !r.starts_with('/')) && !u.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"')
}

fn peer_rate_key(req: &Request) -> String {
    crate::web_ui::peer_rate_key(req.remote_addr().map(|a| a.ip()))
}

fn peer_is_loopback(req: &Request) -> bool {
    req.remote_addr().is_some_and(|a| a.ip().is_loopback())
}

fn with_web_headers(mut resp: Reply) -> Reply {
    resp = resp
        .with_header(header("X-Frame-Options", "DENY"))
        .with_header(header("X-Content-Type-Options", "nosniff"))
        .with_header(header("Referrer-Policy", "no-referrer"));
    resp
}

fn login_reply(code: u16, err_msg: Option<&str>) -> Reply {
    let host_name = crate::remote_common::identity()["name"].as_str().unwrap_or("Fridae server").to_string();
    let html = crate::web_ui::login_page_html(&host_name, VERSION, err_msg);
    with_web_headers(
        reply(code, html.into_bytes(), "text/html; charset=utf-8").with_header(header(
            "Content-Security-Policy",
            "default-src 'self'; img-src 'self' data:; style-src 'unsafe-inline'; script-src 'unsafe-inline'; frame-ancestors 'none'",
        )),
    )
}

fn web_auth_required() -> Reply {
    with_web_headers(reply(401, json!({"error": "Sign in required.", "web_auth_required": true}).to_string().into_bytes(), "application/json"))
}

fn handle_with_web(mut req: Request, token: &str, web: Option<&crate::web_ui::WebState>, allow_mcp: bool) {
    let url = req.url().to_string();
    let path = url.split('?').next().unwrap_or("/").to_string();
    if let Ok(log) = std::env::var("FRIDAE_LOG") {
        // developer aid: note which requests arrive
        use std::io::Write;
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(log) {
            let _ = writeln!(f, "{} {} {}", req.method(), path, head(&req, "User-Agent").contains("Edg"));
        }
    }
    // the AIs' toolbox: its own admission (a chat's key, never the page token; app_mcp::http), strictly loopback-only
    if path == "/mcp" {
        if !allow_mcp || !is_local(&req) || !peer_is_loopback(&req) {
            let _ = req.respond(forbidden());
            return;
        }
        crate::app_mcp::http::serve(req);
        return;
    }

    // External inbound webhook trigger (headless Linux only, works even with --no-web;
    // authenticated per-hook via Bearer / X-Hook-Secret / X-Hub-Signature-256 and isolated
    // onto its own per-peer rate limiter so webhook traffic never trips admin sign-in limits).
    if crate::web_ui::ENABLED_ON_THIS_BUILD
        && *req.method() == Method::Post
        && let Some(hook_id) = path.strip_prefix("/api/hooks/in/")
    {
        if let Some(ws) = web {
            let host_hdr = head(&req, "Host");
            if !ws.host_allowed(&host_hdr) {
                let _ = req.respond(with_web_headers(forbidden()));
                return;
            }
        }
        let peer = peer_rate_key(&req);
        let wrap = |r: Reply| if web.is_some() { with_web_headers(r) } else { r };
        if !crate::server_hooks::check_webhook_rate(&peer) {
            let _ = req.respond(wrap(refuse(429, "Too many webhook attempts. Wait a few minutes and try again.")));
            return;
        }
        let mut raw = Vec::new();
        let _ = std::io::Read::take(req.as_reader(), crate::server_hooks::MAX_RAW_WEBHOOK_BYTES as u64 + 1).read_to_end(&mut raw);
        if raw.len() > crate::server_hooks::MAX_RAW_WEBHOOK_BYTES {
            let _ = req.respond(wrap(refuse(413, "Webhook payload exceeds 256 KB limit.")));
            return;
        }
        let event_hdr = {
            let gh = head(&req, "X-GitHub-Event");
            if !gh.is_empty() {
                gh
            } else {
                let hk = head(&req, "X-Hook-Event");
                if !hk.is_empty() { hk } else { head(&req, "X-Event") }
            }
        };
        let (status, val) = crate::server_hooks::handle_inbound_webhook(
            hook_id,
            &head(&req, "Authorization"),
            &head(&req, "X-Hook-Secret"),
            &head(&req, "X-Hub-Signature-256"),
            &event_hdr,
            &raw,
        );
        if matches!(status, 401 | 403 | 404) {
            crate::server_hooks::record_webhook_failure(&peer);
        } else if status == 200 {
            crate::server_hooks::clear_webhook_failures(&peer);
        }
        let _ = req.respond(wrap(reply(status, val.to_string().into_bytes(), "application/json")));
        return;
    }

    // the page's own files hold no secrets, and a <script> or <link> cannot carry the token (GET/HEAD only)
    let is_read = matches!(*req.method(), Method::Get | Method::Head);
    let open_file = is_read
        && (path.starts_with("/fonts/")
            || path.starts_with("/chunks/")
            || matches!(path.as_str(), "/logo.png" | "/app.js" | "/app.css" | "/graph3d.js" | "/themes.js"));
    let x_token = head(&req, "X-Token");
    let given = Some(x_token.clone()).filter(|t| !t.is_empty()).or_else(|| query(&url, "t")).unwrap_or_default();

    let allowed = if let Some(ws) = web {
        let host_hdr = head(&req, "Host");
        if !ws.host_allowed(&host_hdr) {
            let _ = req.respond(with_web_headers(forbidden()));
            return;
        }
        let peer = peer_rate_key(&req);
        let is_https = peer_is_loopback(&req) && head(&req, "X-Forwarded-Proto").eq_ignore_ascii_case("https");
        let cookie_tok = crate::web_ui::cookie_value(&head(&req, "Cookie"), crate::web_ui::COOKIE_NAME);
        let cookie_ok = cookie_tok.as_deref().is_some_and(|v| ws.valid_session(v));
        let csrf = crate::web_ui::csrf_ok(&head(&req, "X-Fridae-Web"), &head(&req, "Origin"), &host_hdr);

        // In web mode, only X-Token header is accepted on non-`/` routes (and failed X-Token probes are rate-limited).
        let token_ok = if x_token.is_empty() {
            false
        } else if ws.is_rate_limited(&peer) {
            let _ = req.respond(with_web_headers(refuse(429, "Too many attempts. Wait a minute and try again.")));
            return;
        } else if same(&x_token, &ws.access_token) {
            ws.clear_failures(&peer);
            true
        } else {
            if ws.check_and_record_failure(&peer) {
                let _ = req.respond(with_web_headers(refuse(429, "Too many attempts. Wait a minute and try again.")));
            } else {
                let _ = req.respond(web_auth_required());
            }
            return;
        };

        // Headless Linux web auth endpoints (sign-in & sign-out)
        if path == "/api/web-auth" && *req.method() == Method::Post {
            if !csrf {
                let _ = req.respond(with_web_headers(forbidden()));
                return;
            }
            if ws.is_rate_limited(&peer) {
                let _ = req.respond(with_web_headers(refuse(429, "Too many attempts. Wait a minute and try again.")));
                return;
            }
            let body = body_json(&mut req, 4_096);
            let submitted = body["token"].as_str().unwrap_or("").trim();
            if same(submitted, &ws.access_token) {
                ws.clear_failures(&peer);
                let sid = ws.issue_session();
                let resp = with_web_headers(send_json(json!({"ok": true})))
                    .with_header(header("Set-Cookie", &crate::web_ui::WebState::set_session_cookie(&sid, is_https)));
                let _ = req.respond(resp);
            } else if ws.check_and_record_failure(&peer) {
                let _ = req.respond(with_web_headers(refuse(429, "Too many attempts. Wait a minute and try again.")));
            } else {
                let _ = req.respond(with_web_headers(refuse(401, "That token did not match.")));
            }
            return;
        }
        if path == "/api/web-signout" && *req.method() == Method::Post {
            if !token_ok && !(cookie_ok && csrf) {
                let _ = req.respond(with_web_headers(forbidden()));
                return;
            }
            ws.revoke_session(cookie_tok.as_deref());
            let resp = with_web_headers(send_json(json!({"ok": true})))
                .with_header(header("Set-Cookie", &crate::web_ui::WebState::clear_session_cookie(is_https)));
            let _ = req.respond(resp);
            return;
        }

        if is_read && path == "/favicon.ico" {
            let resp = match fs::read(PATHS.kit.join("ui").join("logo.png")) {
                Ok(b) => with_web_headers(reply(200, b, "image/png")),
                Err(_) => with_web_headers(reply(204, Vec::new(), "image/png")),
            };
            let _ = req.respond(resp);
            return;
        }
        // One-click link GET /?t=<token> -> set HttpOnly cookie and 302-redirect to / so token leaves URL bar/history
        if *req.method() == Method::Get && path == "/" {
            if let Some(qtok) = query(&url, "t") {
                // Ignore cross-site subresource loads (e.g. <img src="http://127.0.0.1:47528/?t=bad">) so external
                // pages cannot trip the per-IP lockout against a local user.
                let cross_site_subresource = head(&req, "Sec-Fetch-Site").eq_ignore_ascii_case("cross-site")
                    && !head(&req, "Sec-Fetch-Mode").eq_ignore_ascii_case("navigate");
                if cross_site_subresource {
                    let _ = req.respond(login_reply(401, None));
                    return;
                }
                if ws.is_rate_limited(&peer) {
                    let _ = req.respond(login_reply(429, Some("Too many attempts. Wait a minute and try again.")));
                    return;
                }
                if same(&qtok, &ws.access_token) {
                    ws.clear_failures(&peer);
                    let sid = ws.issue_session();
                    let resp = with_web_headers(
                        Response::from_data(Vec::new())
                            .with_status_code(302)
                            .with_header(header("Location", "/"))
                            .with_header(header("Cache-Control", "no-store"))
                            .with_header(header("Set-Cookie", &crate::web_ui::WebState::set_session_cookie(&sid, is_https))),
                    );
                    let _ = req.respond(resp);
                    return;
                }
                if ws.check_and_record_failure(&peer) {
                    let _ = req.respond(login_reply(429, Some("Too many attempts. Wait a minute and try again.")));
                } else {
                    let _ = req.respond(login_reply(401, Some("That sign-in link expired or did not match.")));
                }
                return;
            }
            if !token_ok && !cookie_ok {
                let _ = req.respond(login_reply(200, None));
                return;
            }
        }

        // In web mode, only /logo.png is public before sign-in; app bundles & fonts require session cookie or token.
        let web_public = is_read && path == "/logo.png";
        if web_public || token_ok {
            true
        } else if cookie_ok {
            if is_read {
                true
            } else if csrf {
                true
            } else {
                let _ = req.respond(with_web_headers(forbidden()));
                return;
            }
        } else {
            let _ = req.respond(web_auth_required());
            return;
        }
    } else {
        // Desktop WebView: strictly loopback Host + static files or per-run token
        let local = is_local(&req);
        local && (open_file || same(&given, token))
    };

    if allowed && path.starts_with("/m/") {
        // a call for another computer: passed on over its pinned connection, its answer streamed back
        crate::remote_client::serve(req, &url);
        return;
    }
    if allowed && *req.method() == Method::Get && path == "/api/events/stream" {
        serve_events_stream(req, &url, web.is_some());
        return;
    }
    if allowed && *req.method() == Method::Get && path == "/api/remote/events/stream" {
        let cursors = query(&url, "cursors").map(|s| unescape(&s));
        crate::remote_client::serve_events_stream(req, cursors.as_deref(), web.is_some());
        return;
    }
    let media_path = ["/media/promo/", "/media/promo-style/", "/media/review/"].iter().any(|p| path.starts_with(p));
    if allowed && is_read && media_path {
        // a <video> or <img> carries the token in the address, like the chat's images (or HttpOnly session cookie in web mode)
        let range = head(&req, "Range");
        let if_range = head(&req, "If-Range");
        let head_only = *req.method() == Method::Head;
        let mut resp = if path.starts_with("/media/promo/") {
            promo_media(&path, &range, &if_range, head_only)
        } else if path.starts_with("/media/review/") {
            review_media(&path, &range, &if_range, head_only)
        } else {
            style_media(&path, &range, &if_range, head_only)
        };
        if web.is_some() {
            resp = resp
                .with_header(header("X-Frame-Options", "DENY"))
                .with_header(header("Referrer-Policy", "no-referrer"));
        }
        let _ = req.respond(resp);
        return;
    }
    if allowed && is_read {
        if let Some((file_path, cache_ctl, sandbox, as_attachment)) = resolve_static_file(&path) {
            let inm = head(&req, "If-None-Match");
            let ae = head(&req, "Accept-Encoding");
            let range = head(&req, "Range");
            let if_range = head(&req, "If-Range");
            let head_only = *req.method() == Method::Head;
            let mut resp = send_file_stream(file_path, &inm, &ae, &range, &if_range, cache_ctl, sandbox, as_attachment, head_only);
            if web.is_some() {
                resp = resp
                    .with_header(header("X-Frame-Options", "DENY"))
                    .with_header(header("Referrer-Policy", "no-referrer"));
            }
            let _ = req.respond(resp);
            return;
        } else if path.starts_with("/chunks/") || path.starts_with("/img/") || path.starts_with("/att/") {
            let mut resp = not_found();
            if web.is_some() {
                resp = with_web_headers(resp);
            }
            let _ = req.respond(resp);
            return;
        }
    }
    let remote_dev = if web.is_none() { head(&req, "X-Remote-Device") } else { String::new() };
    let remote_dev_opt = (!remote_dev.is_empty()).then_some(remote_dev.as_str());
    let mut resp = if !allowed {
        forbidden()
    } else if path.starts_with("/api/chat-relay/") {
        if *req.method() == Method::Get {
            send_json(crate::chat_relay::api_get(&path, &url, remote_dev_opt))
        } else if *req.method() == Method::Post {
            let body = body_json(&mut req, body_limit(&path));
            send_json(crate::chat_relay::api_post(&path, &body, remote_dev_opt))
        } else {
            not_found()
        }
    } else if *req.method() == Method::Get {
        get(&path, &url)
    } else if *req.method() == Method::Head {
        let r = get(&path, &url);
        let code = r.status_code().0;
        let headers: Vec<Header> = r.headers().to_vec();
        let mut out = Response::from_data(Vec::new()).with_status_code(code);
        for h in headers {
            out = out.with_header(h);
        }
        out
    } else if *req.method() == Method::Post {
        let body = body_json(&mut req, body_limit(&path));
        post(&path, body)
    } else {
        not_found()
    };
    if web.is_some() {
        resp = with_web_headers(resp);
    }
    let _ = req.respond(resp);
}

/// The most a POST's body may be: room for a file only on the routes that take one (an attachment, a picture for a
/// texture request, a piece of a project being copied, a chat moved here with its pictures); every other route takes
/// settings and words, and reading more than that would only hold memory.
fn body_limit(path: &str) -> u64 {
    match path {
        "/api/attach" | "/api/texture" | "/api/project-copy" | "/api/chat-move" => 64_000_000,
        _ => 4_000_000,
    }
}

/// Requests served at once, at most: far more than the page and every paired computer's long waits ever need.
const MOST_AT_ONCE: usize = 256;
static SERVING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// One of the `MOST_AT_ONCE` places, given back when dropped (a request's thread that panics gives it back too).
struct Busy;

impl Busy {
    fn take() -> Option<Busy> {
        use std::sync::atomic::Ordering;
        SERVING.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| (n < MOST_AT_ONCE).then_some(n + 1)).ok().map(|_| Busy)
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        SERVING.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// The local server's port and this run's page token, for remote control's listener, which hands a paired computer's
/// requests to this server as the page's own (`remote_host`).
static LOCAL: std::sync::OnceLock<(u16, String)> = std::sync::OnceLock::new();
static WEB: std::sync::OnceLock<Arc<crate::web_ui::WebState>> = std::sync::OnceLock::new();
static SERVERS: Mutex<Vec<Arc<Server>>> = Mutex::new(Vec::new());

/// Unblock all HTTP accept loops immediately on shutdown and wait up to 3s for in-flight requests to drain.
pub fn begin_shutdown() {
    let list: Vec<Arc<Server>> = {
        let mut g = SERVERS.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *g)
    };
    for srv in &list {
        srv.unblock();
    }
    if list.is_empty() {
        return;
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    while SERVING.load(std::sync::atomic::Ordering::SeqCst) > 0 && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(25));
    }
}

pub fn local() -> Option<(u16, String)> {
    LOCAL.get().cloned()
}

pub fn web_state() -> Option<Arc<crate::web_ui::WebState>> {
    WEB.get().cloned()
}

fn spawn_accept_loop(server: Arc<Server>, token: String, web: Option<Arc<crate::web_ui::WebState>>, allow_mcp: bool) {
    SERVERS.lock().unwrap_or_else(|e| e.into_inner()).push(server.clone());
    thread::spawn(move || {
        // one thread per request, so a waiting long-poll never holds up anything else; at most `MOST_AT_ONCE` at
        // once, so a program on this computer that opens connections without end cannot run the app out of threads
        while let Ok(req) = server.recv() {
            let Some(slot) = Busy::take() else {
                let _ = req.respond(Response::from_string("busy").with_status_code(503));
                continue;
            };
            let token = token.clone();
            let web = web.clone();
            thread::spawn(move || {
                handle_with_web(req, &token, web.as_deref(), allow_mcp);
                drop(slot);
            });
        }
    });
}

fn bind_web_listener(host: std::net::IpAddr, explicit_port: Option<u16>) -> Result<Arc<Server>, String> {
    if let Some(p) = explicit_port {
        Server::http((host, p))
            .map(Arc::new)
            .map_err(|e| format!("Could not bind {host}:{p}: {e}"))
    } else {
        Server::http((host, PAGE_PORT))
            .or_else(|_| Server::http((host, 0)))
            .map(Arc::new)
            .map_err(|e| format!("Could not bind {host}: {e}"))
    }
}

/// Start serving; returns the address of the page for the window to open.
/// the page's own port, next to remote control's (47529, 47530); see start
pub const PAGE_PORT: u16 = 47528;

/// Start serving, optionally enabling the headless Linux web UI (`web_cfg`).
/// Guarantees `127.0.0.1` stays reachable for `remote_host` and `/mcp` even when `--web-host` targets a specific LAN IP.
pub fn start_with_web(token: String, web_cfg: Option<crate::web_ui::WebConfig>) -> Result<(String, Option<Arc<crate::web_ui::WebState>>), String> {
    let active_web = web_cfg.filter(|c| c.enabled);
    let (primary, extra_web, local_port, web_out) = if let Some(cfg) = active_web {
        // Always isolate internal loopback (`remote_host` + `/mcp`) onto a dedicated `127.0.0.1:0` listener
        // so `/mcp` is NEVER exposed on the web listener (even on `0.0.0.0` or behind a local TLS reverse proxy).
        let internal = Arc::new(Server::http("127.0.0.1:0").map_err(|e| format!("Could not open internal loopback port: {e}"))?);
        let internal_port = internal.server_addr().to_ip().map(|a| a.port()).unwrap_or(0);
        let web_srv = bind_web_listener(cfg.host, cfg.port)?;
        let web_port = web_srv.server_addr().to_ip().map(|a| a.port()).unwrap_or(0);
        let ws = Arc::new(crate::web_ui::WebState::new(cfg.host, web_port, token.clone(), cfg.allowed_hosts));
        (internal, Some(web_srv), internal_port, Some(ws))
    } else {
        // one fixed port when it is free, so the page keeps one address from launch to launch: what it remembers on this
        // computer (text size, theme, the sidebar's width) is kept by the web view per address, and a new port each time
        // forgot it all at every start. Any free port when that one is taken (a second copy, or another program).
        let srv = Arc::new(
            Server::http(("127.0.0.1", PAGE_PORT))
                .or_else(|_| Server::http("127.0.0.1:0"))
                .map_err(|e| format!("Could not open a local port: {e}"))?,
        );
        let port = srv.server_addr().to_ip().map(|a| a.port()).unwrap_or(0);
        (srv, None, port, None)
    };

    let _ = LOCAL.set((local_port, token.clone()));
    if let Some(ws) = &web_out {
        let _ = WEB.set(ws.clone());
    }
    let url = format!("http://127.0.0.1:{local_port}/?t={token}");
    thread::spawn(textures::watch);
    thread::spawn(team::watch);
    thread::spawn(crate::swarm::watch);
    thread::spawn(promo::watch);
    thread::spawn(crate::limits::watch); // each account's usage limits, asked every five minutes (no tokens)
    thread::spawn(studio_watch::watch);
    thread::spawn(crate::studio_undo::watch);
    thread::spawn(crate::skills::upkeep_watch); // the user's notes checked once a week while no agent works
    // warm the skill index, node discovery, and standby AI processes behind, so the first message after launch is fast
    thread::spawn(|| crate::skills::warm(None));
    thread::spawn(|| { let _ = crate::agy_fast::node_info(); });
    thread::spawn(crate::agents::warm_gemini_standby);
    plugin::start();
    crate::signin::start(); // who is signed in to Claude Code, Cursor and Gemini (Gemini's answer is its model list)
    let default_ai = paths::default_ai();
    match default_ai.as_str() {
        "chatgpt" => codex::load_models(),
        "cursor" => cursor::load_models(),
        "opencode" => {
            opencode::load_models();
            thread::spawn(opencode::warm);
        }
        _ => {}
    }
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(10));
        if crate::agents::shutting() {
            return;
        }
        if default_ai != "chatgpt" {
            codex::load_models();
        }
        if default_ai != "cursor" {
            cursor::load_models();
        }
        if default_ai != "opencode" {
            opencode::load_models();
        }
    });
    if let Some(web_srv) = extra_web {
        spawn_accept_loop(primary, token.clone(), None, true);
        spawn_accept_loop(web_srv, token, web_out.clone(), false);
    } else {
        spawn_accept_loop(primary, token, web_out.clone(), true);
    }
    Ok((url, web_out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streaming_assets_support_gzip_head_ranges_and_utf8_disposition() {
        let dir = crate::paths::test_dir("stream-assets");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let js = dir.join("bundle.js");
        let big = "console.log('fridae 120hz');\n".repeat(120);
        fs::write(&js, big.as_bytes()).unwrap();

        // Gzip compression for compressible >= 1024B
        let resp = send_file_stream(js.clone(), "", "gzip, deflate", "", "", "no-cache", false, false, false);
        assert_eq!(resp.status_code().0, 200);
        assert!(resp.headers().iter().any(|h| h.field.equiv("Content-Encoding") && h.value.as_str() == "gzip"));
        assert!(resp.headers().iter().any(|h| h.field.equiv("Vary") && h.value.as_str() == "Accept-Encoding"));
        assert!(resp.headers().iter().any(|h| h.field.equiv("Last-Modified")));
        let mut gz_bytes = Vec::new();
        resp.into_reader().read_to_end(&mut gz_bytes).unwrap();
        assert!(gz_bytes.len() < big.len() / 2, "gzip should compress repetitive JS significantly");
        let mut decoded = String::new();
        flate2::read::GzDecoder::new(&gz_bytes[..]).read_to_string(&mut decoded).unwrap();
        assert_eq!(decoded, big);

        // HEAD returns empty body with real headers
        let head_resp = send_file_stream(js.clone(), "", "gzip", "", "", "no-cache", false, false, true);
        assert_eq!(head_resp.status_code().0, 200);
        assert!(!head_resp.headers().iter().any(|h| h.field.equiv("Content-Encoding")));
        let mut head_body = Vec::new();
        head_resp.into_reader().read_to_end(&mut head_body).unwrap();
        assert!(head_body.is_empty());

        // RFC 5987 UTF-8 filename* for non-ASCII attachment names
        let disp = attachment_disposition(Path::new("/tmp/café report.html"));
        assert!(disp.contains("filename*=UTF-8''caf%C3%A9%20report.html"), "disp={disp}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_web_pages_open_in_the_browser() {
        assert!(web_link("https://github.com/aprilfridae/fridae") && web_link("http://localhost:5173/x?y=1"));
        for bad in ["file:///etc/passwd", "javascript:alert(1)", "https://", "https:///x", " https://a.b", "https://a.b c", "/Users/x", "ftp://a.b", "https://a.b\n"] {
            assert!(!web_link(bad), "{bad}");
        }
    }

    #[test]
    fn only_the_routes_that_take_a_file_take_a_big_body() {
        assert_eq!(body_limit("/api/attach"), 64_000_000);
        assert_eq!(body_limit("/api/project-copy"), 64_000_000);
        assert_eq!(body_limit("/api/send"), 4_000_000);
        assert_eq!(body_limit("/api/attach/x"), 4_000_000);
    }

    #[test]
    fn reveal_shows_only_local_files_in_the_known_folders() {
        let root = crate::paths::test_dir("reveal");
        let (inside, outside) = (root.join("home"), root.join("elsewhere"));
        fs::create_dir_all(&inside).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(inside.join("a,b.txt"), "x").unwrap();
        fs::write(outside.join("b.txt"), "x").unwrap();
        let roots = [inside.clone()];
        let s = |p: PathBuf| p.display().to_string();
        assert!(may_reveal_in(&s(inside.join("a,b.txt")), &roots));
        assert!(!may_reveal_in(&s(outside.join("b.txt")), &roots), "outside every known folder");
        assert!(!may_reveal_in(&s(inside.join("..").join("elsewhere").join("b.txt")), &roots), "climbing out");
        assert!(!may_reveal_in(&s(inside.join("gone.txt")), &roots), "not there");
        for net in [r"\\evil.example\share\a.exe", "//evil.example/share/a.exe", r"\\?\UNC\evil.example\share\a", r"/\evil.example\share", "relative/a.txt", ""] {
            assert!(!crate::paths::on_local_disk(net) && !may_reveal_in(net, &roots), "{net}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outside.join("b.txt"), inside.join("link.txt")).unwrap();
            assert!(!may_reveal_in(&s(inside.join("link.txt")), &roots), "a link out of the folder");
        }
        assert!(!crate::promo::reveal_path("//evil.example/share/a.exe"), "never handed to the file browser");
    }

    /// A local server on 127.0.0.1 answering as the app's does, with this page token; (its port, the server).
    fn local_server(token: &'static str) -> (u16, Arc<Server>) {
        let server = Arc::new(Server::http("127.0.0.1:0").unwrap());
        let port = server.server_addr().to_ip().unwrap().port();
        let s = server.clone();
        thread::spawn(move || {
            while let Ok(req) = s.recv() {
                thread::spawn(move || handle_with_web(req, token, None, true));
            }
        });
        (port, server)
    }

    fn status_of(agent: &ureq::Agent, method: &str, url: &str, auth: Option<&str>) -> u16 {
        let resp = match method {
            "POST" => {
                let mut r = agent.post(url).header("Content-Type", "application/json").header("Accept", "application/json, text/event-stream");
                if let Some(a) = auth {
                    r = r.header("Authorization", a);
                }
                r.send("{}")
            }
            _ => {
                let mut r = agent.get(url);
                if let Some(a) = auth {
                    r = r.header("Authorization", a);
                }
                r.call()
            }
        };
        resp.unwrap().status().as_u16()
    }

    #[test]
    fn a_chat_key_never_opens_page_routes() {
        let a = crate::app_mcp::test_chat("claude");
        let key = crate::app_mcp::keys::global().prepare(&a.id, "claude", false).raw;
        let (port, server) = local_server("page-token");
        let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).proxy(None).build().into();
        let bearer = format!("Bearer {key}");
        assert_eq!(status_of(&agent, "GET", &format!("http://127.0.0.1:{port}/api/status"), Some(&bearer)), 403);
        assert_eq!(status_of(&agent, "POST", &format!("http://127.0.0.1:{port}/api/rename"), Some(&bearer)), 403);
        // /mcp is routed to the toolbox, where the page token opens nothing
        assert_eq!(status_of(&agent, "POST", &format!("http://127.0.0.1:{port}/mcp?t=page-token"), None), 401);
        server.unblock();
        crate::app_mcp::drop_chat(&a);
    }

    #[test]
    fn attachments_decode_spaces_reject_traversal_and_sandbox_scripts() {
        assert_eq!(safe_segment("my%20file%201.png").as_deref(), Some("my file 1.png"));
        for bad in ["", ".", "..", "%2e%2e", "a%2fb.png", "a%5cb.png", "a%00b.png"] {
            assert_eq!(safe_segment(bad), None, "{bad}");
        }
        let dir = crate::paths::test_dir("att-sandbox");
        fs::create_dir_all(&dir).unwrap();
        let html = dir.join("evil.html");
        fs::write(&html, "<script>alert(1)</script>").unwrap();
        let resp = send_file_with(html, "", "no-cache", true, true);
        let head = |k: &str| resp.headers().iter().find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(k)).map(|h| h.value.as_str().to_string());
        assert_eq!(head("Content-Type").as_deref(), Some("text/plain; charset=utf-8"));
        assert_eq!(head("Content-Security-Policy").as_deref(), Some("sandbox"));
        assert_eq!(head("X-Content-Type-Options").as_deref(), Some("nosniff"));
        assert!(head("Content-Disposition").is_some_and(|v| v.starts_with("attachment;")));
    }

    #[test]
    fn post_rewind_with_resend_deduplicates_via_client_request_id() {
        let a = crate::app_mcp::test_chat("claude");
        let rid = format!("test-rewind-{}", crate::paths::random_hex(4));
        let payload = json!({
            "agent": a.id,
            "n": 0,
            "text": "nonexistent",
            "resend_text": "replacement",
            "client_request_id": rid,
        });
        let parse = |resp: Reply| -> Value {
            let mut buf = Vec::new();
            let mut reader = resp.into_reader();
            std::io::Read::read_to_end(&mut reader, &mut buf).unwrap();
            serde_json::from_slice(&buf).unwrap()
        };
        let first = parse(post("/api/rewind", payload.clone()));
        assert_eq!(first["ok"], false);
        let second = parse(post("/api/rewind", payload));
        assert_eq!(second["deduplicated"], true);
        let conflict = parse(post("/api/fork", json!({"agent": a.id, "upto": 0, "client_request_id": rid})));
        assert_eq!(conflict["conflict"], true);
        crate::app_mcp::drop_chat(&a);
    }
    #[test]
    fn learning_routes_pass_only_entry_ids_to_the_command_line() {
        assert!(learning_entry_id_ok("1796151122822-a1b2c3"));
        for bad in ["", "-rf", "../x", "a b", "id;rm", &"9".repeat(41)] {
            assert!(!learning_entry_id_ok(bad), "{bad}");
        }
        assert!(learning_get("/api/learning/nothing", "/api/learning/nothing").is_none());
        let resp = learning_get("/api/about-you", "/api/about-you").unwrap();
        let mut buf = Vec::new();
        let mut reader = resp.into_reader();
        std::io::Read::read_to_end(&mut reader, &mut buf).unwrap();
        let v: Value = serde_json::from_slice(&buf).unwrap();
        assert_eq!(v["cap"], crate::agents::ABOUT_YOU_CAP);
        assert!(v["text"].is_string() && v["used"].is_u64());
    }

    #[test]
    fn headless_web_ui_enforces_login_cookie_csrf_rate_limit_logout_and_mcp_isolation() {
        let server = Arc::new(Server::http("127.0.0.1:0").unwrap());
        let port = server.server_addr().to_ip().unwrap().port();
        let ws = Arc::new(crate::web_ui::WebState::new(
            std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            port,
            "super-secret-web-token".into(),
            vec![],
        ));
        let s = server.clone();
        let ws_loop = ws.clone();
        thread::spawn(move || {
            while let Ok(req) = s.recv() {
                let ws_req = ws_loop.clone();
                thread::spawn(move || handle_with_web(req, &ws_req.access_token, Some(&ws_req), false));
            }
        });

        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .proxy(None)
            .build()
            .into();
        let base = format!("http://127.0.0.1:{port}");

        // 1. Unauthenticated GET / serves the HTML sign-in gate with security headers
        let r_root = agent.get(&format!("{base}/")).call().unwrap();
        assert_eq!(r_root.status().as_u16(), 200);
        assert_eq!(r_root.headers().get("x-frame-options").and_then(|v| v.to_str().ok()), Some("DENY"));
        let body = r_root.into_body().read_to_string().unwrap();
        assert!(body.contains("Sign in to this server") && body.contains("/api/web-auth"));

        // 2. Unauthenticated GET /api/status, GET /app.js, and POST /app.js all return 401 with web_auth_required
        let r_api = agent.get(&format!("{base}/api/status")).call().unwrap();
        assert_eq!(r_api.status().as_u16(), 401);
        let j_api: Value = serde_json::from_str(&r_api.into_body().read_to_string().unwrap()).unwrap();
        assert_eq!(j_api["web_auth_required"], true);
        assert_eq!(agent.get(&format!("{base}/app.js")).call().unwrap().status().as_u16(), 401);
        assert_eq!(agent.post(&format!("{base}/app.js")).send("{}").unwrap().status().as_u16(), 401);
        assert_eq!(agent.get(&format!("{base}/themes.js")).call().unwrap().status().as_u16(), 401);
        assert_eq!(agent.get(&format!("{base}/chunks/sample.js")).call().unwrap().status().as_u16(), 401);
        // Favicon works pre-auth without error
        let fav_status = agent.get(&format!("{base}/favicon.ico")).call().unwrap().status().as_u16();
        assert!(fav_status == 200 || fav_status == 204, "favicon status={fav_status}");

        // 3. /mcp is refused on a non-MCP web listener (allow_mcp = false)
        let r_mcp = agent.post(&format!("{base}/mcp")).header("Content-Type", "application/json").send("{}").unwrap();
        assert_eq!(r_mcp.status().as_u16(), 403);

        // 4. One-click login GET /?t=<valid> returns 302 to / and sets HttpOnly SameSite=Strict cookie
        let r_link = agent.get(&format!("{base}/?t=super-secret-web-token")).call().unwrap();
        assert_eq!(r_link.status().as_u16(), 302);
        assert_eq!(r_link.headers().get("location").and_then(|v| v.to_str().ok()), Some("/"));
        let set_cookie = r_link.headers().get("set-cookie").and_then(|v| v.to_str().ok()).unwrap().to_string();
        assert!(set_cookie.contains("fridae_web_session=") && set_cookie.contains("HttpOnly") && set_cookie.contains("SameSite=Strict"), "{set_cookie}");
        let cookie_pair = set_cookie.split(';').next().unwrap().to_string();

        // 5. Cookie-authenticated GET /api/status succeeds; /chunks/ rejects path traversal
        let r_ok = agent.get(&format!("{base}/api/status")).header("Cookie", &cookie_pair).call().unwrap();
        assert_eq!(r_ok.status().as_u16(), 200);
        let r_trav = agent.get(&format!("{base}/chunks/../app.js")).header("Cookie", &cookie_pair).call().unwrap();
        assert_eq!(r_trav.status().as_u16(), 404);
        let r_deep = agent.get(&format!("{base}/chunks/sub/a.js")).header("Cookie", &cookie_pair).call().unwrap();
        assert_eq!(r_deep.status().as_u16(), 404);

        // 6. Cookie-authenticated POST without X-Fridae-Web or with foreign Origin is blocked (403)
        let r_no_hdr = agent
            .post(&format!("{base}/api/rename"))
            .header("Cookie", &cookie_pair)
            .header("Content-Type", "application/json")
            .send("{}")
            .unwrap();
        assert_eq!(r_no_hdr.status().as_u16(), 403);

        let r_bad_orig = agent
            .post(&format!("{base}/api/rename"))
            .header("Cookie", &cookie_pair)
            .header("X-Fridae-Web", "1")
            .header("Origin", "https://evil.example")
            .header("Content-Type", "application/json")
            .send("{}")
            .unwrap();
        assert_eq!(r_bad_orig.status().as_u16(), 403);

        // 7. Cookie-authenticated POST with X-Fridae-Web: 1 and matching Origin succeeds
        let r_csrf_ok = agent
            .post(&format!("{base}/api/rename"))
            .header("Cookie", &cookie_pair)
            .header("X-Fridae-Web", "1")
            .header("Origin", &base)
            .header("Content-Type", "application/json")
            .send("{}")
            .unwrap();
        assert_eq!(r_csrf_ok.status().as_u16(), 200);

        // 8. Web sign-out clears session cookie AND revokes session server-side
        let r_out = agent
            .post(&format!("{base}/api/web-signout"))
            .header("Cookie", &cookie_pair)
            .header("X-Fridae-Web", "1")
            .header("Origin", &base)
            .header("Content-Type", "application/json")
            .send("{}")
            .unwrap();
        assert_eq!(r_out.status().as_u16(), 200);
        let clear_cookie = r_out.headers().get("set-cookie").and_then(|v| v.to_str().ok()).unwrap();
        assert!(clear_cookie.contains("Max-Age=0"), "{clear_cookie}");
        let r_reused = agent.get(&format!("{base}/api/status")).header("Cookie", &cookie_pair).call().unwrap();
        assert_eq!(r_reused.status().as_u16(), 401);

        // 8b. Cross-site subresource GET /?t=bad does NOT count toward lockout DoS
        for _ in 0..12 {
            let r_xs = agent
                .get(&format!("{base}/?t=wrong"))
                .header("Sec-Fetch-Site", "cross-site")
                .header("Sec-Fetch-Mode", "no-cors")
                .call()
                .unwrap();
            assert_eq!(r_xs.status().as_u16(), 401);
        }
        assert!(!ws.is_rate_limited("127.0.0.1"));

        // 9. Bad token on POST /api/web-auth returns 401 and rate-limits to 429 after 10 attempts (including X-Token probes)
        for _ in 0..10 {
            let r = agent
                .post(&format!("{base}/api/web-auth"))
                .header("X-Fridae-Web", "1")
                .header("Origin", &base)
                .header("Content-Type", "application/json")
                .send(r#"{"token":"wrong"}"#)
                .unwrap();
            assert_eq!(r.status().as_u16(), 401);
        }
        let r_429 = agent
            .post(&format!("{base}/api/web-auth"))
            .header("X-Fridae-Web", "1")
            .header("Origin", &base)
            .header("Content-Type", "application/json")
            .send(r#"{"token":"super-secret-web-token"}"#)
            .unwrap();
        assert_eq!(r_429.status().as_u16(), 429);
        let r_xtok_429 = agent
            .get(&format!("{base}/api/status"))
            .header("X-Token", "super-secret-web-token")
            .call()
            .unwrap();
        assert_eq!(r_xtok_429.status().as_u16(), 429);

        server.unblock();
    }
}
