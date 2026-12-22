//! The local server the window's page talks to. It only listens on 127.0.0.1
//! and only answers requests that carry this run's secret token.

use std::{
    collections::HashMap,
    fs,
    io::{Cursor, Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use tiny_http::{Header, Method, Request, Response, Server};

use crate::{
    agents::{self, MODELS},
    antigravity, attach, board, codex, cursor, expert_ai, media, opencode,
    paths::{self, PATHS, VERSION},
    plugin, projects, promo, promo_tab, remote_common as rc, textures, update, usage,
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

pub fn send_json(v: Value) -> Reply { reply(200, serde_json::to_vec(&v).unwrap_or_else(|_| b"{}".to_vec()), "application/json") }
fn refuse(code: u16, why: &str) -> Reply { reply(code, serde_json::to_vec(&json!({"error": why})).unwrap_or_else(|_| b"{}".to_vec()), "application/json") }
fn not_found() -> Reply { reply(404, br#"{"error":"not found"}"#.to_vec(), "application/json") }
pub fn forbidden() -> Reply { reply(403, br#"{"error":"forbidden"}"#.to_vec(), "application/json") }
fn json_ok() -> Reply { reply(200, br#"{"ok":true}"#.to_vec(), "application/json") }
fn json_bool(ok: bool) -> Reply { reply(200, if ok { br#"{"ok":true}"#.to_vec() } else { br#"{"ok":false}"#.to_vec() }, "application/json") }
fn json_err(why: impl AsRef<str>) -> Reply { send_json(rc::err_json(why)) }
fn ok_err<E: AsRef<str>>(r: Result<(), E>) -> Reply { r.map_or_else(json_err, |()| json_ok()) }
fn gone() -> Reply { json_err("That chat is gone.") }
fn is_headless_web() -> bool { WEB.get().is_some() || crate::web_ui::ENABLED_ON_THIS_BUILD }
fn stream_resp(code: u16, headers: Vec<Header>, reader: Box<dyn Read + Send>, len: Option<usize>) -> media::Streamed { Response::new(tiny_http::StatusCode(code), headers, reader, len, None) }

fn head_str<'a>(req: &'a Request, name: &'static str) -> &'a str {
    req.headers().iter().find(|h| h.field.equiv(name)).map(|h| h.value.as_str()).unwrap_or("")
}

/// A request header's value, or "" when it was not sent.
pub fn head(req: &Request, name: &'static str) -> String {
    head_str(req, name).to_string()
}

/// The request was addressed to this computer by its local name, as our own page and plugin do.
pub fn is_local(req: &Request) -> bool {
    matches!(head_str(req, "Host").split(':').next().unwrap_or(""), "127.0.0.1" | "localhost")
}

/// The request's body as JSON ({} when it is missing or malformed), reading at most `limit` bytes.
pub fn body_json(req: &mut Request, limit: u64) -> Value {
    let mut raw = Vec::new();
    let _ = req.as_reader().take(limit).read_to_end(&mut raw);
    serde_json::from_slice(&raw).unwrap_or_else(|_| json!({}))
}

fn safe_segment(raw: &str) -> Option<String> {
    let decoded = rc::unescape_url(raw.rsplit(['/', '\\']).next().unwrap_or(""), false);
    (!decoded.is_empty() && decoded != "." && decoded != ".." && !decoded.contains(['/', '\\', '\0']) && paths::base_name(&decoded) == decoded).then_some(decoded)
}

fn is_compressible_type(ctype: &str) -> bool {
    let base = ctype.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    base.starts_with("text/") || matches!(base.as_str(), "application/json" | "application/javascript" | "application/xml" | "image/svg+xml" | "application/wasm")
}

fn accepts_gzip(accept_encoding: &str) -> bool {
    accept_encoding.split(',').any(|part| {
        let mut it = part.trim().split(';');
        it.next().unwrap_or("").trim().eq_ignore_ascii_case("gzip")
            && !it.any(|p| p.trim().strip_prefix("q=").is_some_and(|q| q.trim().parse::<f32>().ok() == Some(0.0)))
    })
}

/// How large a dynamic reply must be before gzip is worth the CPU (small JSON stays whole).
const GZIP_MIN: usize = 2048;

/// `body` gzipped, or as it is when that would not make it smaller. A page asks again for lists that have not changed
/// since: the last few large ones are kept, so the same words are not compressed twice.
fn gzip_once(body: Vec<u8>) -> (bool, Vec<u8>) {
    const KEPT: usize = 4;
    const LARGE: usize = 32 * 1024;
    static LAST: Mutex<std::collections::VecDeque<(Vec<u8>, Vec<u8>)>> = Mutex::new(std::collections::VecDeque::new());
    let last = || LAST.lock().unwrap_or_else(|e| e.into_inner());
    if body.len() >= LARGE && let Some((_, gz)) = last().iter().find(|(raw, _)| *raw == body) {
        return (true, gz.clone());
    }
    let mut enc = flate2::write::GzEncoder::new(Vec::with_capacity(body.len() / 3), flate2::Compression::fast());
    match enc.write_all(&body).and_then(|()| enc.finish()) {
        Ok(gz) if gz.len() < body.len() => {
            if body.len() >= LARGE {
                let mut last = last();
                last.truncate(KEPT - 1);
                last.push_front((body, gz.clone()));
            }
            (true, gz)
        }
        _ => (false, body),
    }
}

/// Gzip a dynamically built reply in place when it is a large compressible type and the request allows it.
/// The original bytes are kept when compression does not make them smaller.
fn gzip_reply(resp: Reply, accept_encoding: &str) -> Reply {
    if !accepts_gzip(accept_encoding) {
        return resp;
    }
    if resp.data_length().unwrap_or(0) < GZIP_MIN {
        return resp;
    }
    let ctype = resp.headers().iter().find(|h| h.field.equiv("Content-Type")).map(|h| h.value.as_str().to_string()).unwrap_or_default();
    if !is_compressible_type(&ctype) {
        return resp;
    }
    let status = resp.status_code();
    let headers = resp.headers().to_vec();
    let (gzipped, body) = gzip_once(resp.into_reader().into_inner());
    let mut out = Response::from_data(body).with_status_code(status);
    for h in headers {
        out.add_header(h);
    }
    if gzipped {
        out = out.with_header(header("Content-Encoding", "gzip")).with_header(header("Vary", "Accept-Encoding"));
    }
    out
}

/// RFC 5987 Content-Disposition header with ASCII fallback + UTF-8 percent-encoded `filename*`.
fn attachment_disposition(path: &Path) -> String {
    let raw = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let ascii: String = raw.chars().filter(|c| (c.is_ascii_graphic() || *c == ' ') && !matches!(*c, '"' | '\\' | ';')).collect();
    let fallback = if ascii.is_empty() { "attachment" } else { &ascii };
    if raw.is_empty() || raw == fallback {
        return format!("attachment; filename=\"{fallback}\"");
    }
    let enc: String = raw.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    format!("attachment; filename=\"{fallback}\"; filename*=UTF-8''{enc}")
}

fn content_type_for(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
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
#[allow(clippy::too_many_arguments)]
fn send_file_stream(path: PathBuf, if_none_match: &str, accept_encoding: &str, range: &str, if_range: &str, cache_ctl: &str, sandbox: bool, as_attachment: bool, head_only: bool) -> media::Streamed {
    use std::io::{Seek, SeekFrom};
    let ctype = content_type_for(&path);
    let scriptable = sandbox && rc::is_scriptable_type(ctype);
    let effective_ctype = if scriptable { "text/plain; charset=utf-8" } else { ctype };
    let Some(meta) = fs::metadata(&path).ok().filter(|m| m.is_file()) else { return media::missing() };
    let len = meta.len();
    let mtime_ns = meta.modified().ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0u128, |d| d.as_nanos());
    let compressible = len >= 1024 && is_compressible_type(effective_ctype);
    let want_gzip = !head_only && compressible && accepts_gzip(accept_encoding);
    let cacheable = len <= STATIC_CACHE_MAX_SRC_BYTES;
    let cached_meta = if cacheable { static_cache_meta(&path, len, mtime_ns) } else { None };
    let (tag, last_mod) = match cached_meta {
        Some((t, lm)) => (t, lm),
        None => (media::file_etag(&meta), meta.modified().ok().map(media::http_date)),
    };

    let mut headers = vec![header("ETag", &tag), header("Cache-Control", cache_ctl), header("X-Content-Type-Options", "nosniff")];
    if let Some(ref lm) = last_mod {
        headers.push(header("Last-Modified", lm));
    }
    if !if_none_match.is_empty() && if_none_match.split(',').any(|p| p.trim() == tag) {
        return stream_resp(304, headers, Box::new(std::io::empty()), Some(0));
    }
    headers.extend([header("Content-Type", effective_ctype), header("Accept-Ranges", "bytes")]);
    if sandbox {
        headers.push(header("Content-Security-Policy", "sandbox"));
        if as_attachment && scriptable {
            headers.push(header("Content-Disposition", &attachment_disposition(&path)));
        }
    }

    let ir = if_range.trim();
    if (ir.is_empty() || ir == tag || last_mod.as_deref() == Some(ir))
        && let Some(res) = media::byte_range(range, len)
    {
        return match res {
            Err(()) => stream_resp(416, vec![header("Content-Range", &format!("bytes */{len}")), header("Content-Type", "text/plain")], Box::new(std::io::empty()), Some(0)),
            Ok((start, end)) => {
                let n = end - start + 1;
                headers.push(header("Content-Range", &format!("bytes {start}-{end}/{len}")));
                if head_only {
                    return stream_resp(206, headers, Box::new(std::io::empty()), Some(n as usize));
                }
                let Ok(mut file) = fs::File::open(&path) else { return media::missing() };
                if file.seek(SeekFrom::Start(start)).is_err() {
                    return media::missing();
                }
                stream_resp(206, headers, Box::new(file.take(n)), Some(n as usize))
            }
        };
    }

    if compressible {
        headers.push(header("Vary", "Accept-Encoding"));
    }
    if head_only {
        stream_resp(200, headers, Box::new(std::io::empty()), Some(len as usize))
    } else if want_gzip {
        headers.push(header("Content-Encoding", "gzip"));
        if cacheable
            && let Some(gz) = cached_static_bytes(&path, len, mtime_ns, &tag, &last_mod, true)
        {
            let gz_len = gz.len();
            return stream_resp(200, headers, Box::new(ArcBytesReader { data: gz, pos: 0 }), Some(gz_len));
        }
        let Ok(file) = fs::File::open(&path) else { return media::missing() };
        stream_resp(200, headers, Box::new(flate2::read::GzEncoder::new(file, flate2::Compression::new(6))), None)
    } else {
        if cacheable && !sandbox
            && let Some(raw) = cached_static_bytes(&path, len, mtime_ns, &tag, &last_mod, false)
        {
            let raw_len = raw.len();
            return stream_resp(200, headers, Box::new(ArcBytesReader { data: raw, pos: 0 }), Some(raw_len));
        }
        let Ok(file) = fs::File::open(&path) else { return media::missing() };
        stream_resp(200, headers, Box::new(file), Some(len as usize))
    }
}

/// Zero-copy `Read` adapter over a shared `Arc<Vec<u8>>` for cached static assets (raw or pre-gzipped).
struct ArcBytesReader {
    data: Arc<Vec<u8>>,
    pos: usize,
}

impl Read for ArcBytesReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let rem = &self.data[self.pos..];
        let n = rem.len().min(buf.len());
        buf[..n].copy_from_slice(&rem[..n]);
        self.pos += n;
        Ok(n)
    }
}

struct CachedStatic {
    len: u64,
    mtime_ns: u128,
    tag: String,
    last_mod: Option<String>,
    raw: Option<Arc<Vec<u8>>>,
    gz: Option<Arc<Vec<u8>>>,
}

const STATIC_CACHE_MAX_FILES: usize = 128;
const STATIC_CACHE_MAX_SRC_BYTES: u64 = 1024 * 1024;
static STATIC_CACHE: std::sync::LazyLock<std::sync::RwLock<HashMap<PathBuf, CachedStatic>>> =
    std::sync::LazyLock::new(|| std::sync::RwLock::new(HashMap::new()));

fn static_cache_meta(path: &Path, len: u64, mtime_ns: u128) -> Option<(String, Option<String>)> {
    let cache = STATIC_CACHE.read().unwrap_or_else(|e| e.into_inner());
    let entry = cache.get(path)?;
    (entry.len == len && entry.mtime_ns == mtime_ns).then(|| (entry.tag.clone(), entry.last_mod.clone()))
}

fn cached_static_bytes(path: &Path, len: u64, mtime_ns: u128, tag: &str, last_mod: &Option<String>, gzip: bool) -> Option<Arc<Vec<u8>>> {
    {
        let cache = STATIC_CACHE.read().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = cache.get(path)
            && entry.len == len
            && entry.mtime_ns == mtime_ns
            && entry.tag == tag
        {
            if let Some(bytes) = if gzip { entry.gz.as_ref() } else { entry.raw.as_ref() } {
                return Some(bytes.clone());
            }
        }
    }
    let file = fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    let cur_len = meta.len();
    let cur_mtime = meta.modified().ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0u128, |d| d.as_nanos());
    if !meta.is_file() || cur_len > STATIC_CACHE_MAX_SRC_BYTES || cur_len != len || cur_mtime != mtime_ns {
        return None;
    }
    let mut raw_bytes = Vec::with_capacity(cur_len as usize);
    if file.take(STATIC_CACHE_MAX_SRC_BYTES + 1).read_to_end(&mut raw_bytes).is_err()
        || raw_bytes.len() as u64 != len
    {
        return None;
    }
    let bytes = if gzip {
        let mut enc = flate2::write::GzEncoder::new(Vec::with_capacity((raw_bytes.len() / 3).max(512)), flate2::Compression::new(6));
        std::io::Write::write_all(&mut enc, &raw_bytes).ok()?;
        let mut out = enc.finish().ok()?;
        out.shrink_to_fit();
        Arc::new(out)
    } else {
        Arc::new(raw_bytes)
    };
    let mut cache = STATIC_CACHE.write().unwrap_or_else(|e| e.into_inner());
    if cache.len() >= STATIC_CACHE_MAX_FILES && !cache.contains_key(path) {
        cache.clear();
    }
    let entry = cache.entry(path.to_path_buf()).or_insert_with(|| CachedStatic {
        len,
        mtime_ns,
        tag: tag.to_string(),
        last_mod: last_mod.clone(),
        raw: None,
        gz: None,
    });
    if entry.len != len || entry.mtime_ns != mtime_ns || entry.tag != tag {
        entry.len = len;
        entry.mtime_ns = mtime_ns;
        entry.tag = tag.to_string();
        entry.last_mod = last_mod.clone();
        entry.raw = None;
        entry.gz = None;
    }
    if gzip {
        entry.gz = Some(bytes.clone());
    } else {
        entry.raw = Some(bytes.clone());
    }
    Some(bytes)
}

/// Resolve static UI / image / attachment routes to `(path, cache_control, sandbox, as_attachment)`.
fn resolve_static_file(path: &str) -> Option<(PathBuf, &'static str, bool, bool)> {
    let ui_file = |rel: &str| crate::ui_sync::resolve_file(rel);
    match path {
        "/" => Some((ui_file("index.html"), "no-cache", false, false)),
        "/logo.png" => Some((ui_file("logo.png"), "public, max-age=3600", false, false)),
        "/app.js" | "/app.css" | "/graph3d.js" | "/themes.js" => Some((ui_file(&paths::base_name(path)), "no-cache", false, false)),
        _ if path.starts_with("/fonts/") => Some((ui_file(&format!("fonts/{}", paths::base_name(path))), "public, max-age=3600", false, false)),
        _ => path
            .strip_prefix("/chunks/")
            .and_then(safe_segment)
            .map(|seg| (ui_file(&format!("chunks/{seg}")), "public, max-age=31536000, immutable", false, false))
            .or_else(|| path.strip_prefix("/img/").and_then(safe_segment).map(|seg| (paths::work("chat-images").join(seg), "public, max-age=3600", true, false)))
            .or_else(|| path.strip_prefix("/att/").and_then(safe_segment).map(|seg| (paths::work("attachments").join(seg), "public, max-age=3600", true, true))),
    }
}

/// GET /api/review?path=<project>: the project's board cards that wait on the user ("Needs you").
fn needs_of(path: &str) -> Value {
    let Some(project) = projects::list().iter().filter_map(|p| p["path"].as_str()).find(|p| projects::same(p, path)).map(str::to_string) else {
        return json!({"ok": false, "error": "That is not one of your projects."});
    };
    let needs: Vec<Value> = board::get(&project)["cards"].as_array().into_iter().flatten().filter(|c| c["column"] == "needs").cloned().collect();
    json!({"ok": true, "project": project, "run": null, "items": [], "needs": needs, "lead_live": false, "waiting": false, "lead_active": false, "experts": {}})
}

#[cfg(test)]
fn send_file_with(path: PathBuf, if_none_match: &str, cache_ctl: &str, sandbox: bool, as_attachment: bool) -> Reply {
    let resp = send_file_stream(path, if_none_match, "", "", "", cache_ctl, sandbox, as_attachment, false);
    let (code, headers) = (resp.status_code().0, resp.headers().to_vec());
    let mut body = Vec::new();
    let _ = resp.into_reader().read_to_end(&mut body);
    headers.into_iter().fold(Response::from_data(body).with_status_code(code), Response::with_header)
}

/// Streams `/media/promo/...`, `/media/promo-style/...`, or `/media/review/...` with byte ranges; `None` for other paths.
fn serve_media(path: &str, range: &str, if_range: &str, head_only: bool) -> Option<media::Streamed> {
    if path.starts_with("/media/promo") && !crate::extensions::enabled("shorts"){return None}
    let found = if let Some(rest) = path.strip_prefix("/media/promo/") {
        let (a, b) = rest.split_once('/').unwrap_or((rest, ""));
        promo::media(&rc::unescape_url(a, false), b)
    } else if let Some(rest) = path.strip_prefix("/media/promo-style/") {
        promo_tab::style_still(&rc::unescape_url(rest, false)).map(|f| (f, "image/jpeg"))
    } else {
        return None;
    };
    Some(found.map_or_else(media::missing, |(file, ctype)| media::serve_with(&file, ctype, range, if_range, head_only)))
}

fn qp(url: &str, key: &str) -> String { rc::query_param(url, key).map(|v| rc::unescape_url(v, false)).unwrap_or_default() }
fn qplus(url: &str, key: &str) -> String { rc::query_param(url, key).map(|v| rc::unescape_url(v, true)).unwrap_or_default() }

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
                    let _g = paths::Lowers(&REFRESHING);
                    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), paths::find_blender().is_some()));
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

pub(crate) fn status() -> Value {
    static CAPS: std::sync::LazyLock<Value> = std::sync::LazyLock::new(crate::caps::table);
    static WORK_DIR_STR: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| PATHS.work.display().to_string());
    crate::claude_live::refresh_models();
    codex::refresh_models();
    cursor::refresh_models(); // asks Cursor again while its list is empty (signed out or offline when the app started)
    opencode::refresh_models();
    crate::signin::refresh(); // who is signed in to Claude Code, Cursor and Gemini: asked again every few minutes at most
    // Decide first_run before loading config snapshot so autonomous_agents resolves consistently on a brand-new install.
    let mut cfg = paths::load_config_arc();
    let first_run_open = if cfg.get("first_run").and_then(Value::as_str) == Some("done") {
        false
    } else {
        let open = first_run::open_in(&cfg);
        cfg = paths::load_config_arc();
        open
    };
    let default_ai = paths::default_ai_in(&cfg);
    let installed = paths::installed_ais();
    let agent_ok = match default_ai {
        "gemini" => installed.gemini,
        "chatgpt" => installed.chatgpt,
        "cursor" => installed.cursor,
        "opencode" => installed.opencode,
        _ => installed.claude,
    };
    let guarded = paths::status_guarded();
    let web_mode = WEB.get().is_some();
    let pairs_owned = |ms: Vec<(String, String)>| -> Vec<Value> {
        ms.into_iter().map(|(id, name)| Value::Array(vec![Value::String(id), Value::String(name)])).collect()
    };
    let (gem_models, gem_places) = antigravity::models_and_places();
    let gem_default = antigravity::default_model_in(&gem_models);
    let (any_busy, slots_used) = agents::busy_and_slots();
    json!({
        "agent": agent_ok,
        "ai": {
            "default": default_ai,
            "installed": {"claude": installed.claude, "gemini": installed.gemini, "chatgpt": installed.chatgpt, "cursor": installed.cursor, "opencode": installed.opencode},
            "install": crate::ai_install::state(),
            "offered": paths::AIS,
            "caps": CAPS.clone(),
            "opencode": opencode::state(),
            "sign_in": crate::signin::state(),
            "accounts": crate::accounts::state(),
            "models": {"claude": pairs_owned(crate::claude_live::models()), "gemini": pairs_owned(gem_models), "chatgpt": pairs_owned(codex::models()), "cursor": pairs_owned(cursor::models()), "opencode": pairs_owned(opencode::models())},
            // a Gemini chat's menu is its own account's: Google offers a used-up account Hydrogen alone
            "models_by_place": {"gemini": gem_places},
            "model_efforts": {"chatgpt": codex::model_efforts()},
            "default_models": {"claude": "opus", "gemini": gem_default, "chatgpt": codex::default_model(), "cursor": cursor::default_model(), "opencode": opencode::default_model()},
        },
        "studio": paths::studio_mcp().is_some(), "blender": blender_found(),
        "busy": any_busy, "max_agents": Value::Null, "slots_used": slots_used, "models": MODELS,
        "limits": crate::limits::state(), "plugin": plugin::status(), "git": projects::git_installed(), "gemini": guarded.gemini, "gemini_api": guarded.gemini_api, "gemini_images": guarded.gemini_images, "compact_idle": paths::compact_idle_in(&cfg), "compact_after": paths::compact_after_in(&cfg), "env_keys": guarded.env_keys, "settings_put_back": guarded.put_back, "alerts": paths::cfg_bool_in(&cfg, crate::alerts::KEY, true), "background_mode": paths::background_mode_on_in(&cfg), "version": VERSION, "update": update::state(), "ui_sync": crate::ui_sync::state(), "commands": guarded.commands, "remote_asks": crate::remote_host::asks_waiting(),
        // a brand-new install: the empty start shows the welcome card (server/first_run.rs)
        "first_run": first_run_open,
        "prompt_suggestions": paths::prompt_suggestions_on_in(&cfg),
        "official_plugins":crate::extensions::status(), "shorts_panel": crate::extensions::enabled("shorts") && paths::shorts_panel_on_in(&cfg),
        "web_mode": web_mode,
        "always_on_capable": crate::web_ui::ENABLED_ON_THIS_BUILD,
        "local_agents_capable": true,
        "web_work_dir": web_mode.then(|| WORK_DIR_STR.as_str()),
    })
}

static BOOT: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| crate::remote_common::random_hex(8));

/// Writes the initial SSE response headers onto a raw `tiny_http` writer so chunks flush immediately with zero 8 KB buffering.
pub(crate) fn write_sse_head(w: &mut dyn std::io::Write, web_mode: bool) -> std::io::Result<()> {
    let extra = if web_mode { "X-Frame-Options: DENY\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n" } else { "" };
    write!(w, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-cache, no-store\r\nTransfer-Encoding: chunked\r\nX-Accel-Buffering: no\r\n{extra}\r\n")?;
    w.flush()
}

pub(crate) fn write_sse_chunk(w: &mut dyn std::io::Write, payload: &[u8]) -> std::io::Result<()> {
    if payload.is_empty() { return Ok(()); }
    write!(w, "{:x}\r\n", payload.len())?;
    w.write_all(payload)?;
    w.write_all(b"\r\n")?;
    w.flush()
}

pub(crate) fn write_sse_end(w: &mut dyn std::io::Write) { let _ = w.write_all(b"0\r\n\r\n").and_then(|_| w.flush()); }

fn serve_events_stream(req: Request, url: &str, web_mode: bool) {
    // a page that shows only the latest turns of each chat asks for no more when it has to be told all of them again
    let recent = rc::query_param(url, "recent") == Some("1");
    let (mut cursor, mut w) = (rc::query_param(url, "after").and_then(|v| v.parse().ok()).unwrap_or(0usize), req.into_writer());
    if write_sse_head(&mut *w, web_mode).is_err() || write_sse_chunk(&mut *w, b": ok\n\n").is_err() { return; }
    let mut chunk = Vec::with_capacity(4096);
    while !agents::shutting() {
        let mut evs = agents::events_for_page(cursor, 15.0, recent);
        if agents::shutting() { break; }
        if !evs.is_empty() {
            // Brief 20ms burst-gather window when streaming deltas so rapid multi-chat events coalesce into one chunk.
            let terminal = evs.iter().any(|e| e.is_terminal);
            if !terminal && evs.len() < 64 {
                let more = agents::events_for_page(evs.iter().map(|e| e.id).max().unwrap_or(cursor).max(cursor), 0.02, false);
                evs.extend(more);
            }
            cursor = evs.iter().map(|e| e.id).max().unwrap_or(cursor).max(cursor);
            chunk.clear();
            chunk.extend_from_slice(b"data: {\"events\":[");
            for (i, ev) in evs.iter().enumerate() {
                if i > 0 {
                    chunk.push(b',');
                }
                chunk.extend_from_slice(ev.json.as_bytes());
            }
            chunk.extend_from_slice(b"],\"boot\":\"");
            chunk.extend_from_slice(BOOT.as_bytes());
            chunk.extend_from_slice(b"\"}\n\n");
            if write_sse_chunk(&mut *w, &chunk).is_err() { return; }
            if chunk.capacity() > 65_536 {
                chunk = Vec::with_capacity(4096);
            }
        } else if write_sse_chunk(&mut *w, b": ping\n\n").is_err() {
            return;
        }
    }
    write_sse_end(&mut *w);
}

fn events_json_bytes(evs: &[agents::BusEvent], boot: &str) -> Vec<u8> {
    let cap = 32 + boot.len() + evs.iter().map(|e| e.json.len() + 1).sum::<usize>();
    let mut out = Vec::with_capacity(cap);
    out.extend_from_slice(b"{\"events\":[");
    for (i, ev) in evs.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        out.extend_from_slice(ev.json.as_bytes());
    }
    out.extend_from_slice(b"],\"boot\":");
    let _ = serde_json::to_writer(&mut out, boot);
    out.push(b'}');
    out
}

fn get(path: &str, url: &str) -> Reply {
    if let Some(e)=crate::extensions::blocked(path,&Value::Null){return json_err(e)}
    if path=="/api/official-plugins"{return send_json(crate::extensions::status())}
    let q_opt = |k: &str| rc::query_param(url, k).map(|v| rc::unescape_url(v, false));
    match path {
        "/api/status" => send_json(status()),
        "/api/user-theme" => send_json(crate::user_theme::snapshot()),
        "/api/promos" | "/api/shorts" => send_json(promo_tab::list_filtered(&qp(url, "agent"))),
        "/api/shorts/guides" => send_json(crate::shorts_guides::api_get()),
        "/api/shorts/connections" => send_json(crate::shorts_publish::api_get_connections()),
        "/api/shorts/schedule" => send_json(crate::shorts_publish::api_get_schedule(&qp(url, "chat"))),
        "/api/shorts/stats" => send_json(crate::shorts_publish::api_stats(&json!({
            "since": rc::query_param(url, "since").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0),
            "refresh": rc::query_param(url, "refresh").as_deref() == Some("1"),
        }))),
        "/api/routines" => send_json(crate::routines::api_get()),
        "/api/agy-fast" => send_json(crate::agy_fast::status()),
        "/api/knowledge-graph" => send_json(crate::knowledge_graph::graph()),
        "/api/skills" => send_json(crate::skills::api_get()),
        "/api/remote/host" => send_json(crate::remote_host::api_get()),
        "/api/remote/asks" => send_json(crate::remote_host::asks_waiting()),
        "/api/remote/machines" => send_json(crate::remote_client::api_machines()),
        "/api/mentions" => send_json(mentions(&qp(url, "path"))),
        "/api/chat-usage" => send_json(usage::chat_total(&qp(url, "chat"))),
        "/api/knowledge-note" => send_json(crate::knowledge_graph::note(&qp(url, "path"))),
        "/api/notes" => send_json(crate::notes::info(&qp(url, "path"))),
        "/api/project-scripts" => {
            let project = qp(url, "project");
            let chat = q_opt("chat");
            send_json(crate::project_scripts::api_get(&project, chat.as_deref()))
        }
        "/api/chat-page" => {
            let offset = |key| q_opt(key).and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
            send_json(agents::get(&qp(url, "chat"))
                .map(|a| a.history_before(offset("before"), offset("users")))
                .unwrap_or_else(|| json!({"ok":false})))
        }
        "/api/events" => {
            let after = rc::query_param(url, "after").and_then(|v| v.parse().ok()).unwrap_or(0);
            let wait = rc::query_param(url, "wait").and_then(|v| v.parse().ok()).unwrap_or(20.0);
            let evs = agents::events_for_page(after, wait, after == 0 && q_opt("recent").as_deref() == Some("1"));
            let body = events_json_bytes(&evs, &BOOT);
            Response::from_data(body).with_header(header("Content-Type", "application/json; charset=utf-8")).with_header(header("Cache-Control", "no-store"))
        }
        "/api/history" => reply(200, agents::history_reply(), "application/json"),
        "/api/search" => send_json(crate::search::search(&qplus(url, "q"))),
        "/api/changes" => {
            let chat = qp(url, "chat");
            let project = agents::get(&chat).and_then(|a| a.work_folder()).or_else(|| crate::turns::saved_project(&chat));
            send_json(crate::turns::api(project.as_deref(), rc::query_param(url, "before").unwrap_or(""), rc::query_param(url, "after").unwrap_or("")))
        }
        "/api/projects" => send_json(json!({"projects": projects::list(), "official_plugins":crate::extensions::status(), "default_parent": projects::default_parent().display().to_string(), "default_parent_plain": projects::default_parent_plain().display().to_string(), "git": projects::git_installed()})),
        "/api/codemap" => {
            let project = qp(url, "path");
            send_json(if project.is_empty() || !paths::on_local_disk(&project) || !projects::known(&project) { json!({"none": true, "ok": false, "error": "Unknown project."}) } else { crate::codemap::view(&project) })
        }
        "/api/skill-list" => {
            let project = qp(url, "path");
            send_json(json!({"skills": crate::skills::names(Some(project.as_str()).filter(|p| !p.is_empty() && projects::known(p)))}))
        }
        "/api/memory" => {
            let (kind, project, q) = (q_opt("kind"), q_opt("project"), q_opt("q"));
            let limit = rc::query_param(url, "limit").and_then(|v| v.parse().ok()).unwrap_or(20);
            send_json(crate::memory::api_get(kind.as_deref(), project.as_deref(), q.as_deref(), rc::query_param(url, "include_guides") == Some("1"), limit))
        }
        "/api/github/status" => send_json(crate::github::status(q_opt("project").as_deref())),
        "/api/agy-swarm" => send_json(crate::agy_helpers::swarm_api(&qp(url, "chat"))),
        "/api/review" => send_json(needs_of(&qp(url, "path"))),
        "/api/rag/status" => send_json(crate::rag::status(rc::query_param(url, "mode"))),
        "/api/stt" => send_json(crate::stt::status()),
        "/api/tts" => send_json(crate::tts::status()),
        "/api/tts/elevenlabs" => send_json(crate::tts::elevenlabs_get()),
        "/api/ui-sync/manifest" => send_json(crate::ui_sync::manifest_api()),
        "/api/dev-releases/manifest" => send_json(update::dev_releases_manifest()),
        "/api/vault-sync" => send_json(crate::vault_sync::status()),
        _ => learning_get(path, url).unwrap_or_else(not_found),
    }
}

// learning loop routes
// The learning loop's `/api/learning/...` routes (docs/superpowers/specs/2026-12-02-learning-loop-design.md). Each
// task adds its own arms here, and nowhere else in this file.

/// `GET /api/learning/...`: None when the path is not one of them.
fn learning_get(path: &str, url: &str) -> Option<Reply> {
    Some(match path {
        "/api/learning/settings" => {
            let mut v = paths::learning_settings();
            v["defaults"] = crate::learning::review::defaults();
            send_json(v)
        }
        "/api/about-you" => {
            let text = crate::memory::read_about_you(&PATHS.home);
            send_json(json!({"text": text, "used": text.chars().count(), "cap": crate::agents::ABOUT_YOU_CAP}))
        }
        "/api/learning/history" => {
            let limit = rc::query_param(url, "limit").and_then(|n| n.parse::<u32>().ok()).unwrap_or(50).clamp(1, 500).to_string();
            let mut args = vec!["learn", "history", "--json", "--limit", &limit];
            if let Some(b) = rc::query_param(url, "before").filter(|b| learning_entry_id_ok(b)) {
                args.extend(["--before", b]);
            }
            send_json(match learning_cli(&args, None) {
                Some(Value::Array(mut v)) => {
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
        "/api/skills/cleanup" => send_json(crate::skill_usage::summary()),
        "/api/learning/pending" => send_json(match learning_cli(&["learn", "pending", "--json"], None) {
            Some(v @ Value::Array(_)) => json!({"ok": true, "items": v}),
            _ => json!({"ok": false, "items": [], "error": "What waits for your OK could not be read."}),
        }),
        "/api/tasks" => {
            let body = crate::task_queue::list_json_bytes(
                rc::query_param(url, "agent_id"),
                rc::query_param(url, "state"),
                rc::query_param(url, "project"),
            );
            Response::from_data(body)
                .with_header(header("Content-Type", "application/json; charset=utf-8"))
                .with_header(header("Cache-Control", "no-store"))
        }
        "/api/hooks" => send_json(crate::server_hooks::list_json()),
        "/api/marketplace" => {
            let (q, cat) = (rc::query_param(url, "q").map(|s| rc::unescape_url(s, true)), rc::query_param(url, "category").map(|s| rc::unescape_url(s, true)));
            let refresh = matches!(rc::query_param(url, "refresh"), Some("1" | "true"));
            send_json(crate::skill_marketplace::catalog_json(q.as_deref(), cat.as_deref(), refresh))
        }
        "/api/chats/search" => {
            let q = qplus(url, "q");
            let limit = rc::query_param(url, "limit").and_then(|n| n.parse::<usize>().ok()).unwrap_or(20).clamp(1, 50);
            send_json(past_chats(q.trim(), limit))
        }
        _ => return None,
    })
}

/// `GET /api/chats/search`: the chats whose words match, best first, each with its project's name and (the top one)
/// the matched message in full, as the page shows them.
fn past_chats(q: &str, limit: usize) -> Value {
    if q.is_empty() {
        crate::chat_index::warm(); // the search box opened
    }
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
fn learning_cli(args: &[&str], stdin: Option<&str>) -> Option<Value> {
    let timeout = Duration::from_secs(20);
    let (out, _, ok) = match stdin {
        Some(input) => crate::signin::run_fed(paths::cli(args), timeout, Some(input.to_string()), "learning", &|| false)?,
        None => crate::signin::run_limited(paths::cli(args), timeout)?,
    };
    ok.then(|| serde_json::from_str(out.trim()).ok()).flatten()
}

/// The chat a learning route names (`chat`, or `agent` as the other routes say it).
fn learning_chat(body: &Value) -> Option<Arc<agents::Agent>> {
    body["chat"].as_str().or_else(|| body["agent"].as_str()).filter(|c| !c.is_empty()).and_then(agents::get)
}

/// A chip item's new status on its chat (`learned_item`), when the request names the chat and the review.
fn learning_item_put(body: &Value, item: &str, status: &str, extra: Value) {
    let review = body["review"].as_str().unwrap_or("");
    if let (Some(agent), false, false) = (learning_chat(body), review.is_empty(), item.is_empty()) {
        agent.put("learned_item", crate::learning::item_event(review, item, status, extra));
    }
}

fn learning_undo_cli(id: &str) -> Result<Value, Reply> {
    if !learning_entry_id_ok(id) {
        return Err(send_json(json!({"ok": false, "why": "No such change"})));
    }
    Ok(learning_cli(&["learn", "undo", id, "--by", "user", "--json"], None).unwrap_or_else(|| json!({"ok": false, "why": "The change could not be undone."})))
}

/// `POST /api/learning/...`.
fn learning_post(path: &str, body: &Value) -> Reply {
    match path {
        "/api/about-you" => {
            let text = body["text"].as_str().unwrap_or("");
            match crate::memory::write_about_you(text) {
                Ok(mem_res) => {
                    let _ = learning_cli(&["learn", "profile", "--json"], Some(&json!({"text": text}).to_string()));
                    send_json(mem_res)
                }
                Err(why) => send_json(json!({"ok": false, "why": why, "error": why})),
            }
        }
        "/api/learning/undo" => learning_undo_cli(body["id"].as_str().unwrap_or("")).map_or_else(|r| r, send_json),
        "/api/skills/cleanup" => {
            let key = body["key"].as_str().unwrap_or("");
            if key.is_empty() || key.len() > 600 || key.contains('\0') || key.split('/').any(|p| p == ".." || p.is_empty()) {
                return json_err("No such skill.");
            }
            send_json(match body["action"].as_str() {
                Some("keep") => crate::skill_usage::keep(key),
                Some("restore") => crate::skill_usage::restore(key),
                _ => rc::err_json("action must be keep or restore."),
            })
        }
        "/api/learning/run" => {
            let Some(agent) = learning_chat(body) else { return gone() };
            let source = body["source"].as_str().unwrap_or("").trim().to_string();
            if source.is_empty() {
                return send_json(crate::learning::ask_now(&agent));
            }
            if let Some(why) = agent.refuses_messages() {
                return json_err(why);
            }
            match crate::learning::source_message(&source) {
                Err(why) => json_err(why),
                Ok(text) => {
                    agent.put("user", json!({"text": format!("/learn {source}"), "from": "you"}));
                    crate::learning::source_started(&agent.id);
                    let ask = agents::Ask { shown: true, from: agents::Sender::You, ..build_ask(body) };
                    thread::spawn(move || agent.ask(&text, &ask));
                    send_json(json!({"ok": true, "now": true, "source": true}))
                }
            }
        }
        "/api/learning/decide" => {
            let (id, action) = (body["id"].as_str().unwrap_or(""), body["action"].as_str().unwrap_or(""));
            if !learning_entry_id_ok(id) || !matches!(action, "save" | "skip") {
                return send_json(json!({"ok": false, "why": "Nothing waits under that id."}));
            }
            let out = learning_cli(&["learn", "decide", id, action, "--json"], None).unwrap_or_else(|| json!({"ok": false, "why": "It could not be saved."}));
            if out["ok"] == true {
                learning_item_put(body, id, out["status"].as_str().unwrap_or(if action == "save" { "saved" } else { "rejected" }), json!({"entry": out["entry"], "path": out["path"]}));
            }
            send_json(out)
        }
        "/api/learning/item-undo" => {
            let entry = body["entry"].as_str().unwrap_or("");
            if let Some(gid) = entry.strip_prefix("guide:") {
                let redo = body["redo"] == true;
                let out = crate::shorts_guides::undo_receipt_entry(gid, redo);
                if out["ok"] == true {
                    let (status, extra) = if redo {
                        ("saved", json!({"entry": out["undo"]}))
                    } else {
                        ("undone", json!({"undo_entry": out["undo"]}))
                    };
                    learning_item_put(body, body["item"].as_str().unwrap_or(""), status, extra);
                }
                return send_json(out);
            }
            let mut out = match learning_undo_cli(entry) {
                Ok(v) => v,
                Err(r) => return r,
            };
            if out["ok"] == true {
                let undo = learning_cli(&["learn", "history", "--json", "--limit", "20"], None)
                    .and_then(|h| h.as_array().and_then(|a| a.iter().find(|l| l["undoes"] == entry).map(|l| l["id"].clone())))
                    .unwrap_or(Value::Null);
                out["undo"] = undo.clone();
                let (status, extra) = if body["redo"] == true { ("saved", json!({"entry": undo})) } else { ("undone", json!({"undo_entry": undo})) };
                learning_item_put(body, body["item"].as_str().unwrap_or(""), status, extra);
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
pub(crate) fn restart_into_update() {
    agents::shut_down();
    if update::apply(true) {
        std::process::exit(0);
    }
}

fn build_ask(body: &Value) -> agents::Ask {
    let flag = |k: &str| body[k].as_bool().unwrap_or(false);
    let str_opt = |k: &str| body[k].as_str().map(str::to_string);
    let overnight = flag("overnight");
    agents::Ask {
        selftest: flag("selftest"),
        gemini: flag("gemini"),
        autopilot: flag("autopilot"),
        overnight,
        full: overnight || flag("full"),
        model: str_opt("model"),
        effort: str_opt("effort"),
        attachments: body["attachments"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect(),
        kickoff: str_opt("kickoff"),
        app: flag("app"),
        silent: false,
        steer: body["steer"].as_bool(),
        shorts_voice: str_opt("shorts_voice"),
        shorts_guide: str_opt("shorts_guide"),
        // what the page sends is the user's (an app-marked one is logged as the app's, `agents::sender_for`)
        from: agents::Sender::You,
        ..Default::default()
    }
}


fn synthesize_patterns(body: &Value) -> Reply {
    static SYNTH_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if SYNTH_BUSY.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return json_err("Pattern synthesis is already running.");
    }
    let _guard = paths::Lowers(&SYNTH_BUSY);
    let ag = body["agent_id"].as_str().map(str::trim).filter(|s| !s.is_empty()).and_then(crate::server_agents::get);
    let recent_notes: Vec<String> = fs::read_dir(crate::notes::all_dir(&PATHS.home)).into_iter().flatten().flatten().take(12)
        .filter(|e| e.path().extension().is_some_and(|x| x == "md"))
        .filter_map(|e| fs::read_to_string(e.path()).ok())
        .map(|t| t.chars().take(400).collect()).collect();
    let reflections = ag.as_ref().map(|a| a.reflections.clone()).unwrap_or_default();
    let prompt = crate::learning::synthesis::build_synthesis_prompt(&crate::memory::read_about_you(&PATHS.home), &crate::learning::synthesis::read_change_history_tail(80), &recent_notes, ag.as_ref().map(|a| a.name.as_str()), &reflections);
    let base = agents::Writer { ai: paths::default_ai(), account: 1, account_name: None, model: None, session: None, folder: None };
    let Some(writer) = crate::learning::review::reviewer_writer(&base) else { return json_err("No reviewer model is configured for synthesis.") };
    match crate::learning::review::ask_fast(&writer, &prompt, Duration::from_secs(45)) {
        Ok((raw, used)) => {
            crate::usage::record_tagged(&writer.ai, (writer.account, writer.account_name.as_deref()), "", None, &used, None, Some("synthesis"));
            send_json(json!({"ok": true, "patterns": crate::learning::synthesis::validate_patterns(&raw).iter().map(|c| c.to_json()).collect::<Vec<_>>()}))
        }
        Err(e) => json_err(format!("Synthesis did not finish: {e}")),
    }
}

fn post(path: &str, body: Value) -> Reply {
    if let Some(e)=crate::extensions::blocked(path,&body){return json_err(e)}
    if path=="/api/official-plugins"{return send_json(crate::extensions::handle(&body))}
    match path {
        "/api/issues" => return send_json(crate::issues::handle(&body)),
        "/api/vault-sync" => return send_json(crate::vault_sync::handle(&body)),
        "/api/compact-settings" => return send_json(paths::set_compact_settings(&body)),
        "/api/theme-now" => return send_json(crate::app_mcp::events::report_theme(&body)),
        "/api/user-theme" => return send_json(crate::user_theme::handle_post(&body)),
        "/api/memory" => return send_json(crate::memory::api_post(&body)),
        "/api/memory/sync" => return send_json(crate::memory::sync::handle_sync_post(&body)),
        "/api/skills" => return send_json(crate::skills::api_post(&body)),
        "/api/promo" => return send_json(promo::act(&body)),
        "/api/promo-engine" => return send_json(promo::engine(&body)),
        "/api/promo-start" | "/api/shorts/start" => return send_json(promo_tab::start(&body)),
        "/api/shorts/guides" => return send_json(crate::shorts_guides::api_post(&body)),
        "/api/shorts/login" => return send_json(crate::shorts_login::api(&body)),
        "/api/shorts/connections" => return send_json(crate::shorts_publish::api_post_connections(&body)),
        "/api/shorts/schedule" => return send_json(crate::shorts_publish::api_post_schedule(&body)),
        "/api/shorts/stats" => return send_json(crate::shorts_publish::api_stats(&body)),
        "/api/project-copy" => return send_json(crate::project_copy::api(&body)),
        "/api/alerts" => return send_json(crate::alerts::set(&body)),
        "/api/background-mode" => return send_json(paths::set_background_mode(&body)),
        "/api/prompt-suggestions" => return send_json(paths::set_prompt_suggestions(&body)),
        "/api/shorts-panel" => return send_json(paths::set_shorts_panel(&body)),
        "/api/remote/host" => return send_json(crate::remote_host::api_post(&body)),
        "/api/remote/answer" => return send_json(crate::remote_host::answer_asker(&body)),
        "/api/rag/mode" => return send_json(crate::rag::choose(&body)),
        "/api/rag/setup" => return send_json(crate::rag::setup(&body)),
        "/api/stt/setup" => return send_json(crate::stt::setup()),
        "/api/transcribe" => return send_json(crate::stt::transcribe(&body["data"].as_str().unwrap_or(""))),
        "/api/tts/setup" => return send_json(match body["engine"].as_str() {
            None | Some("") | Some("caramel-2") => crate::tts::setup(),
            Some("supertonic-3") => crate::tts::setup_supertonic(),
            Some(_) => json!({"ok": false, "error": "Unknown voice engine."}),
        }),
        "/api/tts/settings" => return send_json(crate::tts::set_settings(&body)),
        "/api/tts/speak" => return send_json(crate::tts::speak(&body)),
        "/api/tts/remove" => return send_json(match body["engine"].as_str() {
            None | Some("") | Some("caramel-2") => crate::tts::remove(),
            Some("supertonic-3") => crate::tts::remove_supertonic(),
            Some(_) => json!({"ok": false, "error": "Unknown voice engine."}),
        }),
        "/api/tts/elevenlabs" => return send_json(crate::tts::elevenlabs_post(&body)),
        "/api/rag/test" => return send_json(crate::rag::test_query(&body)),
        "/api/routines" => return send_json(crate::routines::api_post(&body)),
        "/api/marketplace" => return send_json(crate::skill_marketplace::handle_post(&body)),
        "/api/learning/settings" => return send_json(paths::set_learning_settings(&body)),
        "/api/chat/answer" => return send_json(crate::app_mcp::tools::ask::answer(&body)),
        "/api/promo-styles" => return send_json(promo_tab::styles()),
        "/api/first-run" => return send_json(first_run::finish()),
        "/api/diagnostic" => return send_json(diag::report()),
        "/api/rag/rebuild" => return send_json(crate::rag::rebuild()),
        _ => {}
    }
    let text_of = |key: &str| body[key].as_str().unwrap_or("").to_string();
    let flag = |key: &str| body[key].as_bool().unwrap_or(false);
    let target = body["agent"].as_str().filter(|s| !s.is_empty()).and_then(agents::get);
    match path {
        "/api/send" => {
            // Stale clients must not send a retired browser request to a native CLI.
            if retired_browser_request(&body) {
                return json_err("Gemini Web was removed. Refresh and select a native model.");
            }
            if let Some(why) = target.as_ref().and_then(|a| a.refuses_messages()) {
                return json_err(why);
            }
            let agent_key = target.as_ref().map(|a| a.id.as_str()).unwrap_or("");
            send_json(crate::orchestrator::RECEIPTS.check_or_record(body["client_request_id"].as_str(), agent_key, "send", || {
                let text = text_of("text").trim().to_string();
                let ask = build_ask(&body);
                if let Some(agent) = target.clone().filter(|_| !text.is_empty() || !ask.attachments.is_empty()) {
                    let text = if text.is_empty() { "Look at what I attached.".to_string() } else { text };
                    let compact_first = flag("compact_first");
                    thread::spawn(move || {
                        if compact_first { agent.compact_then_ask(&text, &ask); } else { agent.ask(&text, &ask); }
                    });
                }
                json!({"ok": target.is_some()})
            }))
        }
        "/api/multi-send" => send_json(crate::multi_send::handle(&body)),
        "/api/compact" => target.map_or_else(gone, |a| ok_err(a.compact("manual"))),
        "/api/notes-open" => json_bool(crate::notes::open(&text_of("scope"), &text_of("path"))),
        "/api/knowledge-open" => send_json(crate::knowledge_graph::open(&text_of("path"))),
        "/api/changes/revert" | "/api/changes/put-back" => {
            let chat = text_of("chat");
            crate::orchestrator::EFFECTS.await_pending(&chat);
            let live = agents::get(&chat);
            if live.as_ref().is_some_and(|a| a.busy()) {
                return json_err("Wait until this chat has finished its turn.");
            }
            let project = live.and_then(|a| a.work_folder()).or_else(|| crate::turns::saved_project(&chat));
            if let Some(p) = project.as_deref() {
                let active: Vec<PathBuf> = agents::agents().into_iter().filter(|a| a.busy()).filter_map(|a| a.work_folder().map(PathBuf::from)).collect();
                if !crate::turns::is_restore_isolated(Path::new(p), &active) {
                    return json_err("Wait until every chat on this project has finished.");
                }
            }
            if path == "/api/changes/put-back" {
                return send_json(crate::turns::put_back(project.as_deref(), &text_of("undo")));
            }
            let files: Vec<String> = [text_of("old"), text_of("path")].into_iter().filter(|p| !p.is_empty()).collect();
            send_json(crate::turns::revert(project.as_deref(), &text_of("before"), &text_of("after"), &files))
        }
        "/api/undo-night" => match target {
            Some(a) => send_json(a.undo_night(flag("files_only"))),
            None => send_json(json!({"ok": false, "text": "That chat is gone."})),
        },
        "/api/chat-tree" => match (target, body["project"].as_str().filter(|p| !p.is_empty())) {
            (Some(a), _) => send_json(a.workspace_api(body["action"].as_str().unwrap_or(""),body["method"].as_str())),
            // before a chat is made: whether its project can give it a worktree, and if not, why not
            (None, Some(p)) if projects::known(p) => {
                send_json(crate::jj::probe(Path::new(p)))
            }
            _ => send_json(json!({"ok": false, "error": "That chat is gone."})),
        },
        "/api/usage" => {
            if crate::limits::stale(Duration::from_secs(60)) {
                crate::limits::wake_watch();
            }
            let since = body["since"].as_f64().unwrap_or(0.0);
            send_json(json!({"ok": true, "records": usage::since(since), "learning": usage::learning_summary(since)}))
        }
        "/api/stop" => {
            let agent_key = target.as_ref().map(|a| a.id.as_str()).unwrap_or("");
            send_json(crate::orchestrator::RECEIPTS.check_or_record(body["client_request_id"].as_str(), agent_key, "stop", || {
                if let Some(a) = target.clone() {
                    a.stop_with_helpers();
                }
                rc::ok_json()
            }))
        }
        "/api/new" => {
            if body["tree"]==true {
                let method=body["method"].as_str().map(str::to_owned).unwrap_or_else(crate::extensions::method);
                if method!="auto" {
                    let p=body["project"].as_str().unwrap_or("");
                    if !projects::known(p){return json_err("Choose a registered project for the workspace.")}
                    if let Err(e)=crate::jj::choose(Path::new(p),&method){return json_err(e)}
                }
            }
            let agent = agents::new_agent(body["ai"].as_str());
            let (mut proj_json, mut account_num, mut tree) = (None, None, None);
            if let Some(a) = &agent {
                if let Some(proj) = body["project"].as_str().map(str::trim).filter(|p| !p.is_empty())
                    && let Ok(p) = {
                        // Never silently run `git init` on an already-known project (e.g. a Shorts project created without git).
                        let init_git = !projects::known(proj) && body["git"].as_bool().unwrap_or(true);
                        projects::add_with_git(proj, body["kind"].as_str(), init_git)
                    }
                {
                    if let Some(pp) = p["path"].as_str() {
                        a.set_project(pp);
                    }
                    proj_json = Some(p);
                    if body["tree"] == true {
                        tree = Some(match a.want_workspace(true,body["method"].as_str()) {
                            Ok(()) => json!({"ok": true}),
                            Err(e) => json!({"ok": false, "error": e}),
                        });
                    }
                }
                if let Some(acct) = body["account"].as_str().map(str::trim).filter(|s| !s.is_empty())
                    && let Ok(n) = a.pick_account(acct)
                {
                    account_num = Some(n);
                }
            }
            send_json(json!({"ok": agent.is_some(), "agent": agent.map(|a| a.id.clone()), "project": proj_json, "account": account_num, "tree": tree}))
        }
        "/api/project-scripts" => return send_json({
            let mut b = body.clone();
            if b["action"].as_str() == Some("run")
                && let Some(chat) = b["chat"].as_str().filter(|s| !s.is_empty())
                && let Some(agent) = agents::get(chat)
            {
                if let Some(folder) = agent.work_folder() {
                    b["cwd"] = json!(folder);
                }
                if let Some(tree) = agent.tree() {
                    b["branch"] = json!(tree.branch);
                }
                if b["project"].as_str().is_none_or(|p| p.trim().is_empty())
                    && let Some(project) = agent.project()
                {
                    b["project"] = json!(project);
                }
            }
            crate::project_scripts::api_post(&b)
        }),
        "/api/project" => {
            let path = text_of("path");
            let done = |r: Result<Value, String>| match r {
                Ok(p) => {
                    let used = target.as_ref().filter(|a| !agents::is_protected_standing_chat(&a.id)).is_some_and(|a| a.set_project(p["path"].as_str().unwrap_or("")));
                    send_json(json!({"ok": true, "project": p, "used": used}))
                }
                Err(e) => json_err(e),
            };
            match text_of("action").as_str() {
                "create" => {
                    let raw_kind = body["kind"].as_str();
                    let is_shorts_kind = raw_kind.is_some_and(|k| k.trim().eq_ignore_ascii_case("shorts"));
                    let kind_arg = if is_shorts_kind { Some("plain") } else { raw_kind };
                    let want_shorts = body["shorts"].as_bool().or(is_shorts_kind.then_some(true));
                    done(projects::create(&text_of("name"), body["parent"].as_str(), flag("git"), kind_arg).and_then(|mut p| {
                        if let Some(on) = want_shorts
                            && let Some(made_path) = p["path"].as_str().map(str::to_string)
                        {
                            let note = p["note"].clone();
                            p = projects::set_shorts(&made_path, on)?;
                            p["note"] = note;
                        }
                        Ok(p)
                    }))
                }
                "add" | "use" => {
                    let act_name = text_of("action");
                    let raw_kind = body["kind"].as_str();
                    let is_shorts_kind = raw_kind.is_some_and(|k| k.trim().eq_ignore_ascii_case("shorts"));
                    let kind_arg = if is_shorts_kind { Some("plain") } else { raw_kind };
                    let want_shorts = body["shorts"].as_bool().or(is_shorts_kind.then_some(true));
                    let already_known = projects::known(&path);
                    let dedicated_shorts = is_shorts_kind || (kind_arg != Some("game") && want_shorts == Some(true));
                    let init_git = if act_name == "use" || already_known {
                        body["git"].as_bool().unwrap_or(false)
                    } else {
                        body["git"].as_bool().unwrap_or(!dedicated_shorts)
                    };
                    done(projects::add_with_git(&path, kind_arg, init_git).and_then(|mut p| {
                        if let Some(on) = want_shorts
                            && let Some(added_path) = p["path"].as_str().map(str::to_string)
                        {
                            let note = p["note"].clone();
                            p = projects::set_shorts(&added_path, on)?;
                            p["note"] = note;
                        }
                        Ok(p)
                    }))
                }
                "kind" => done(projects::set_kind(&path, &text_of("kind"))),
                "shorts" => done(projects::set_shorts(&path, flag("on"))),
                "box" => done(projects::set_box(&path, &text_of("box"))),
                "icon" => done(projects::set_icon(&path, body.get("icon").and_then(Value::as_str), body.get("color").and_then(Value::as_str))),
                "rename" => done(projects::rename(&path, &text_of("name"))),
                "pick" => send_json(json!({"ok": true, "path": projects::pick_folder()})),
                "open" => json_bool(projects::open(&path, &text_of("what"))),
                "read" => send_json(projects::read_bible(&path)),
                "apps" => send_json(json!({"ok": true, "apps": projects::open_with()})),
                "forget" => { projects::forget(&path); json_ok() }
                "delete" => ok_err(agents::delete_project(&path, flag("trash"))),
                _ => json_err("Unknown action."),
            }
        }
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
                Err(e) => json_err(e),
            },
            "remove" => send_json(json!({"ok": plugin::remove(), "plugin": plugin::status()})),
            "revert" => match target.as_ref().map(|a| a.turn_started()).filter(|&t| t > 0.0) {
                Some(since) if target.as_ref().is_some_and(|a| !a.busy()) => send_json(plugin::revert(since)),
                Some(_) => send_json(json!({"ok": false, "text": "Stop the agent first, then undo."})),
                None => send_json(json!({"ok": false, "text": "This chat has not done anything in this session."})),
            },
            _ => json_bool(false),
        },
        "/api/chat-model" => target.map_or_else(gone, |a| { a.set_pick(body["model"].as_str(), body["effort"].as_str()); json_ok() }),
        "/api/chat-account" => target.map_or_else(gone, |a| match a.pick_account(&text_of("account")) {
            Ok(n) => send_json(json!({"ok": true, "account": n})),
            Err(e) => json_err(e),
        }),
        "/api/ai" => {
            let choice = text_of("choice");
            match &target {
                Some(agent) => match agent.switch_ai(&choice) {
                    Ok(switched) => send_json(json!({"ok": true, "switched": switched})),
                    Err(e) => json_err(e),
                },
                None if !text_of("agent").is_empty() => gone(),
                None if paths::AIS.contains(&choice.as_str()) => {
                    paths::update_config(|cfg| cfg.insert("chat_ai".into(), json!(choice)));
                    json_ok()
                }
                None => json_bool(false),
            }
        }
        "/api/accounts" => {
            let (ai, name) = (text_of("ai"), text_of("name"));
            match text_of("action").as_str() {
                "add" => send_json(crate::signin::add_account(&ai, body["elsewhere"] == true)),
                "remove" if crate::accounts::folder_of(&ai, &name).is_some() => {
                    crate::signin::forget(&crate::accounts::id_of(&ai, &name));
                    agents::account_removed(&ai, &name);
                    send_json(json!({"ok": true, "left": crate::accounts::remove(&ai, &name).map(|d| d.display().to_string())}))
                }
                _ => json_bool(false),
            }
        }
        "/api/signin" => {
            let (ai, act) = (text_of("ai"), text_of("action"));
            if matches!(act.as_str(), "login" | "paste" | "check") {
                crate::limits::wake_watch();
            }
            send_json(match act.as_str() {
                "login" => crate::signin::login_start(&ai, body["sure"] == true, body["elsewhere"] == true),
                "paste" => crate::signin::login_paste(&ai, &text_of("text")),
                "logout" => { crate::limits::wake_watch(); crate::signin::logout(&ai) }
                "cancel" => { crate::signin::login_cancel(&ai); crate::signin::login_state(&ai) }
                "check" => { crate::signin::check(&ai, true); crate::signin::login_state(&ai) }
                _ => crate::signin::login_state(&ai),
            })
        }
        "/api/opencode" => match text_of("action").as_str() {
            "login" => send_json(opencode::login_start()),
            "open" => json_bool(opencode::login_open()),
            "cancel" => { opencode::login_cancel(); send_json(opencode::login_state()) }
            "model" => ok_err(opencode::remember_pick(&text_of("model"))),
            _ => send_json(opencode::login_state()),
        },
        p if p.starts_with("/api/github/") => send_json(crate::github::post(p, &body)),
        "/api/rename" => {
            if target.as_ref().is_some_and(|a| agents::is_protected_standing_chat(&a.id)) {
                json_err("Director's standing chat cannot be renamed.")
            } else {
                json_bool(target.as_ref().is_some_and(|a| a.rename(&text_of("name"))))
            }
        }
        "/api/btw" => {
            let quote = body["quote"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.chars().take(4000).collect::<String>());
            send_json(match target.as_ref().and_then(|a| a.refuses_messages()) {
                Some(why) => rc::err_json(why),
                None => target.as_ref().and_then(|a| a.btw_with_quote(&text_of("question"), quote.as_deref())).map_or_else(|| json!({"ok": false}), |bid| json!({"ok": true, "bid": bid})),
            })
        }
        "/api/send-now" => json_bool(target.as_ref().is_some_and(|a| a.send_now(&text_of("qid")))),
        "/api/unqueue" => json_bool(target.as_ref().is_some_and(|a| a.unqueue(&text_of("qid")))),
        "/api/app-card" => json_bool(crate::app_mcp::card::answer(&text_of("agent"), &text_of("card"), text_of("answer") == "allow")),
        "/api/board" => {
            let project = text_of("path");
            if project.is_empty() || !paths::on_local_disk(&project) || !projects::known(&project) {
                send_json(json!({"ok": false, "cards": [], "error": "Unknown project."}))
            } else if body["action"].is_string() {
                send_json(board::act(&project, &body))
            } else {
                send_json(board::get(&project))
            }
        }
        "/api/experts" => {
            if body["expert"].is_string() && let Err(e) = expert_ai::set_entry(&text_of("expert"), &text_of("ai"), &text_of("model")) {
                return json_err(e);
            }
            if let Some(on) = body["lead_may_pick"].as_bool() {
                paths::update_config(|cfg| cfg.insert(expert_ai::LEAD_PICKS.into(), json!(on)));
            }
            send_json(json!({"ok": true, "list": expert_ai::listing()}))
        }
        "/api/commands" => {
            let names: Vec<String> = body["names"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
            send_json(json!({"ok": true, "commands": paths::set_allowed(&names, flag("allow"))}))
        }
        "/api/settings-start" => json_bool(paths::answer_start_note(flag("take_file"))),
        "/api/run-once" => json_bool(opencode::approve_once(&text_of("agent"), &text_of("command"))),
        "/api/git" => send_json(projects::git(&text_of("path"), &text_of("action"), &body)),
        "/api/pick-files" => send_json(json!({"paths": promo::pick_files(&text_of("kind"))})),
        "/api/copy" => json_bool(textures::set_clipboard_text(&text_of("text"))),
        "/api/texture" => {
            let rid = paths::base_name(&text_of("id"));
            let Some(req) = textures::find(&rid) else { return json_bool(false) };
            let prompt = req["prompt"].as_str().unwrap_or("");
            match text_of("action").as_str() {
                "open" => {
                    let copied = textures::set_clipboard_text(prompt);
                    let page = std::env::var("FRIDAE_GEMINI_URL").unwrap_or_else(|_| "https://gemini.google.com/app".to_string());
                    if copied && paths::open_that(page).is_ok() {
                        textures::paste_into_gemini();
                    }
                    send_json(json!({"ok": true, "copied": copied}))
                }
                "copy" => json_bool(textures::set_clipboard_text(prompt)),
                "skip" => json_bool(textures::skip(&rid)),
                "image" => json_bool(attach::decode(&text_of("data")).and_then(|raw| image::load_from_memory(&raw).ok()).is_some_and(|i| textures::fulfil(&rid, &i))),
                _ => json_bool(false),
            }
        }
        "/api/update" => {
            match text_of("action").as_str() {
                "check" => { thread::spawn(|| update::run(Some(true))); }
                "auto" => update::set_auto(flag("value")),
                "channel" => {
                    update::set_channel(&text_of("value"));
                    thread::spawn(|| update::run(None));
                }
                "page" => { update::open_page(); }
                "install" if update::ready() => { thread::spawn(restart_into_update); }
                _ => {}
            }
            send_json(json!({"ok": true, "update": update::state()}))
        }
        "/api/ui-sync" => {
            match text_of("action").as_str() {
                "sync" => { thread::spawn(|| { let _ = crate::ui_sync::sync_now(); }); }
                "toggle" => {
                    let on = flag("value");
                    crate::ui_sync::set_enabled(on);
                    if on { thread::spawn(|| { let _ = crate::ui_sync::sync_now(); }); }
                }
                "clear" => crate::ui_sync::clear_live(),
                _ => {}
            }
            send_json(json!({"ok": true, "ui_sync": crate::ui_sync::state()}))
        }
        "/api/open-chat" => {
            let recent = body["recent"] == true;
            let agent = agents::open_chat_for_page(&text_of("id"), recent);
            let snapshot = agent.as_ref().map(|a| a.page_snapshot(recent));
            send_json(json!({"ok": agent.is_some(), "agent": agent.map(|a| a.id.clone()), "snapshot": snapshot}))
        }
        "/api/chat-import" => send_json(crate::chat_import::api(&body)),
        "/api/delete-chat" => json_bool(text_of("confirm").trim().eq_ignore_ascii_case("delete") && agents::delete_chat(&text_of("id"))),
        "/api/restore-chat" => json_bool(agents::restore_chat(&text_of("id"))),
        "/api/chat-pin" => json_bool(agents::set_pinned(&text_of("id"), body["on"].as_bool().unwrap_or(true))),
        "/api/chat-unread" | "/api/chat-snooze" | "/api/chat-group" => json_bool(agents::org_post(path, &body)),
        "/api/chat-project" => {
            let proj = text_of("project");
            send_json(match agents::move_chat_project(&text_of("id"), &proj) {
                Ok(moved) => json!({"ok": true, "moved": moved, "project": if proj.trim().is_empty() { json!({"path": ""}) } else { projects::describe(proj.trim()) }}),
                Err(e) => rc::err_json(e),
            })
        }
        "/api/chat-archive" => match text_of("action").as_str() {
            "put_back" => json_bool(agents::unarchive_chat(&text_of("id"))),
            _ => ok_err(agents::archive_chat(&text_of("id"))),
        },
        "/api/chat-move" => {
            let (id, mv) = (text_of("agent"), text_of("move"));
            let answer = match text_of("action").as_str() {
                "check" => Ok(agents::move_check(&text_of("ai"))),
                "hold" => agents::hold_for_move(&id, flag("on"), &mv, flag("workspace")).map(|source| json!({"source": source})),
                "out" => agents::move_out(&id, &mv).map(|mut chat| {
                    chat["from"] = rc::identity()["name"].clone();
                    json!({"chat": chat})
                }),
                "in" => agents::move_in(&body["chat"], body["project"].as_str(), rc::identity()["name"].as_str().unwrap_or(""), &mv).map(|agent| json!({"agent": agent})),
                "away" => agents::moved_away(&id, &mv).map(|()| json!({})),
                _ => Err("Unknown action.".to_string()),
            };
            send_json(match answer {
                Ok(mut v) => { v["ok"] = json!(true); v }
                Err(e) => rc::err_json(e),
            })
        }
        "/api/attach" => match if flag("voice") { attach::save_voice(&text_of("data")) } else { attach::save_attachment(&text_of("data"), body["filename"].as_str()) } {
            Some(mut got) => {
                got["ok"] = json!(true);
                got["url"] = json!(format!("/att/{}", got["name"].as_str().unwrap_or("")));
                send_json(got)
            }
            None => send_json(json!({"ok": false, "url": null})),
        },
        "/api/attach/start" => match attach::begin_upload(body["filename"].as_str(), body["size"].as_u64()) {
            Ok(got) => send_json(got),
            Err(e) => send_json(json!({"ok": false, "error": e})),
        },
        "/api/attach/finish" => match attach::finish_upload(&text_of("id"), body["preview"].as_str()) {
            Ok(got) => send_json(got),
            Err(e) => send_json(json!({"ok": false, "error": e})),
        },
        "/api/attach/abort" => {
            attach::abort_upload(&text_of("id"));
            send_json(json!({"ok": true}))
        }
        "/api/env-keys" => {
            paths::update_config(|cfg| cfg.insert("use_env_keys".into(), json!(flag("on"))));
            send_json(json!({"ok": true, "env_keys": paths::env_keys_on()}))
        }
        "/api/gemini" => {
            paths::update_config(|cfg| {
                if !body["use_api"].is_null() {
                    cfg.insert("gemini_use_api".into(), json!(flag("use_api")));
                }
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
        "/api/alert-test" => {
            let chat = target.as_ref().map(|a| a.id.clone()).or_else(|| agents::agents().first().map(|a| a.id.clone())).unwrap_or_default();
            send_json(crate::alerts::test(&chat))
        }
        "/api/agy-fast" => send_json(match text_of("action").as_str() {
            "toggle" => crate::agy_fast::set_enabled(body["enabled"].as_bool().unwrap_or(true)),
            "check" => crate::agy_fast::check_live(),
            "install_cli" => crate::agy_fast::install_cli_plugin(),
            "remove_cli" => crate::agy_fast::remove_cli_plugin(),
            _ => crate::agy_fast::status(),
        }),
        p if p.starts_with("/api/learning/") || matches!(p, "/api/about-you" | "/api/skills/cleanup" | "/api/chat/answer") => {
            if p == "/api/learning/synthesize" { synthesize_patterns(&body) } else { learning_post(p, &body) }
        }
        "/api/remote/discover" | "/api/remote/pair" | "/api/remote/ask" | "/api/remote/ask-wait" | "/api/remote/forget" => send_json(crate::remote_client::api_post(path, &body)),
        "/api/remove" => {
            if let Some(a) = target {
                if agents::is_protected_standing_chat(&a.id) {
                    return json_err("Director's permanent conversation stays open. Use Clear conversation to reset it.");
                }
                agents::remove_agent(&a.id);
            }
            json_ok()
        }
        "/api/setup" => { thread::spawn(agents::run_setup); json_ok() }
        "/api/connect" => send_json(json!({"text": agents::connect_other_agents()})),
        "/api/open-link" => {
            let url = text_of("url");
            if is_headless_web() {
                if crate::signin::sign_in_link(&url) { send_json(json!({"ok": false, "headless": true})) } else { json_bool(false) }
            } else {
                json_bool(crate::signin::open_link(&url))
            }
        }
        "/api/open-url" => {
            if is_headless_web() {
                send_json(json!({"ok": false, "headless": true}))
            } else {
                json_bool(web_link(&text_of("url")) && paths::open_that(text_of("url")).is_ok())
            }
        }
        "/api/rewind" => match (target, body["n"].as_u64()) {
            (Some(a), Some(n)) => {
                let (req_id, was) = (body["client_request_id"].as_str(), text_of("text"));
                let resend = body["resend_text"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
                let op = if resend.is_some() { "rewind_send" } else { "rewind" };
                send_json(crate::orchestrator::RECEIPTS.check_or_record(req_id, &a.id, op, || {
                    let res = match &resend {
                        Some(r) => a.rewind_and_send(n as usize, &was, r, &build_ask(&body)),
                        None => a.rewind(n as usize, &was),
                    };
                    match res { Ok(()) => rc::ok_json(), Err(e) => rc::err_json(e) }
                }))
            }
            _ => gone(),
        },
        "/api/fork" => target.map_or_else(gone, |a| {
            let upto = body["upto"].as_u64().unwrap_or(u64::MAX) as usize;
            send_json(crate::orchestrator::RECEIPTS.check_or_record(body["client_request_id"].as_str(), &a.id, "fork", || match a.fork(upto) {
                Ok(chat) => json!({"ok": true, "agent": chat.id}),
                Err(e) => rc::err_json(e),
            }))
        }),
        "/api/export-chat" => target.map_or_else(gone, |a| {
            let home = paths::home_dir();
            let dir = Some(home.join("Downloads")).filter(|d| d.is_dir()).unwrap_or(home);
            match a.export_markdown(&dir) {
                Ok(file) => {
                    let path = file.display().to_string();
                    promo::reveal_path(&path);
                    send_json(json!({"ok": true, "path": path}))
                }
                Err(e) => json_err(e),
            }
        }),
        "/api/reveal" => {
            let p = text_of("path");
            json_bool(may_reveal(&p) && promo::reveal_path(&p))
        }
        "/api/tasks" => {
            let res = crate::task_queue::handle_post(&body);
            if res["ok"] == true {
                crate::task_queue::wake_dispatcher();
                agents::BUS.put("tasks_changed", json!({}));
            }
            send_json(res)
        }
        "/api/hooks" => send_json(crate::server_hooks::handle_post(&body)),
        "/api/open" => {
            let _ = fs::create_dir_all(&PATHS.work);
            if is_headless_web() {
                send_json(json!({"ok": false, "headless": true, "path": PATHS.work.display().to_string()}))
            } else {
                let _ = paths::open_that(&PATHS.work);
                json_ok()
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
fn may_reveal(path: &str) -> bool { may_reveal_in(path, &reveal_roots()) }

fn reveal_roots() -> Vec<PathBuf> {
    let mut roots = vec![crate::paths::home_dir(), PATHS.home.clone(), PATHS.work.clone(), crate::paths::private_dir()];
    roots.extend(crate::projects::saved_paths().into_iter().filter(|p| crate::paths::on_local_disk(p)).map(PathBuf::from));
    roots
}

fn may_reveal_in(path: &str, roots: &[PathBuf]) -> bool {
    if !crate::paths::on_local_disk(path) { return false; }
    let Ok(real) = Path::new(path).canonicalize() else { return false };
    roots.iter().filter(|r| !r.as_os_str().is_empty()).filter_map(|r| r.canonicalize().ok()).any(|r| real.starts_with(r))
}

fn web_link(url: &str) -> bool {
    let u = url.trim();
    u.len() < 4096 && u == url && u.strip_prefix("https://").or_else(|| u.strip_prefix("http://")).is_some_and(|r| !r.is_empty() && !r.starts_with('/')) && !u.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"')
}

fn peer_rate_key(req: &Request) -> String { crate::web_ui::peer_rate_key(req.remote_addr().map(|a| a.ip())) }
fn peer_is_loopback(req: &Request) -> bool { req.remote_addr().is_some_and(|a| a.ip().is_loopback()) }
const RATE_LIMIT_MSG: &str = "Too many attempts. Wait a minute and try again.";

fn with_web_headers(resp: Reply) -> Reply {
    resp.with_header(header("X-Frame-Options", "DENY")).with_header(header("X-Content-Type-Options", "nosniff")).with_header(header("Referrer-Policy", "no-referrer"))
}

fn with_web_stream_headers(mut resp: media::Streamed, web_mode: bool) -> media::Streamed {
    if web_mode {
        resp = resp.with_header(header("X-Frame-Options", "DENY")).with_header(header("Referrer-Policy", "no-referrer"));
    }
    resp
}

fn login_reply(code: u16, err_msg: Option<&str>) -> Reply {
    let html = crate::web_ui::login_page_html(rc::identity()["name"].as_str().unwrap_or("Fridae server"), VERSION, err_msg);
    with_web_headers(reply(code, html.into_bytes(), "text/html; charset=utf-8").with_header(header("Content-Security-Policy", "default-src 'self'; img-src 'self' data:; style-src 'unsafe-inline'; script-src 'unsafe-inline'; frame-ancestors 'none'")))
}

fn web_auth_required() -> Reply {
    with_web_headers(reply(401, br#"{"error":"Sign in required.","web_auth_required":true}"#.to_vec(), "application/json"))
}

fn handle_webhook(req: &mut Request, hook_id: &str, web: Option<&crate::web_ui::WebState>) -> Reply {
    let wrap = |r: Reply| if web.is_some() { with_web_headers(r) } else { r };
    if let Some(ws) = web && !ws.host_allowed(head_str(req, "Host")) {
        return with_web_headers(forbidden());
    }
    let peer = peer_rate_key(req);
    if !crate::server_hooks::check_webhook_rate(&peer) {
        return wrap(refuse(429, "Too many webhook attempts. Wait a few minutes and try again."));
    }
    let mut raw = Vec::new();
    let _ = req.as_reader().take(crate::server_hooks::MAX_RAW_WEBHOOK_BYTES as u64 + 1).read_to_end(&mut raw);
    if raw.len() > crate::server_hooks::MAX_RAW_WEBHOOK_BYTES {
        return wrap(refuse(413, "Webhook payload exceeds 256 KB limit."));
    }
    let event_hdr = ["X-GitHub-Event", "X-Hook-Event", "X-Event"].into_iter().map(|h| head_str(req, h)).find(|v| !v.is_empty()).unwrap_or("");
    let (status, val) = crate::server_hooks::handle_inbound_webhook(
        hook_id,
        head_str(req, "Authorization"),
        head_str(req, "X-Hook-Secret"),
        head_str(req, "X-Hub-Signature-256"),
        event_hdr,
        &raw,
    );
    if matches!(status, 401 | 403 | 404) {
        crate::server_hooks::record_webhook_failure(&peer);
    } else if status == 200 {
        crate::server_hooks::clear_webhook_failures(&peer);
    }
    wrap(reply(status, serde_json::to_vec(&val).unwrap_or_else(|_| b"{}".to_vec()), "application/json"))
}

enum TokenCheck {
    Ok,
    Limited,
    Bad,
}

fn check_web_token(ws: &crate::web_ui::WebState, peer: &str, candidate: &str) -> TokenCheck {
    if ws.is_rate_limited(peer) {
        TokenCheck::Limited
    } else if rc::same(candidate, &ws.access_token) {
        ws.clear_failures(peer);
        TokenCheck::Ok
    } else if ws.check_and_record_failure(peer) {
        TokenCheck::Limited
    } else {
        TokenCheck::Bad
    }
}

/// Enforces web-mode host validation, session/token auth, CSRF, rate limiting, and `/api/web-auth` / `/api/web-signout` / `GET /?t=`.
/// Returns `Ok(())` when the request may proceed to app routes, or `Err(reply)` to short-circuit.
fn authorize_web(req: &mut Request, url: &str, path: &str, is_read: bool, x_token: &str, ws: &crate::web_ui::WebState) -> Result<(), Reply> {
    if !ws.host_allowed(head_str(req, "Host")) {
        return Err(with_web_headers(forbidden()));
    }
    let cookie_ok = crate::web_ui::cookie_value_str(head_str(req, "Cookie"), crate::web_ui::COOKIE_NAME)
        .is_some_and(|v| ws.valid_session(v));
    let rate_err = || with_web_headers(refuse(429, RATE_LIMIT_MSG));
    let make_session_cookie = |r: Reply, is_https: bool| {
        let sid = ws.issue_session();
        with_web_headers(r).with_header(header("Set-Cookie", &crate::web_ui::WebState::set_session_cookie(&sid, is_https)))
    };

    let token_ok = if x_token.is_empty() {
        false
    } else {
        let peer = peer_rate_key(req);
        match check_web_token(ws, &peer, x_token) {
            TokenCheck::Ok => true,
            TokenCheck::Limited => return Err(rate_err()),
            TokenCheck::Bad => return Err(web_auth_required()),
        }
    };

    let csrf = !is_read && crate::web_ui::csrf_ok(head_str(req, "X-Fridae-Web"), head_str(req, "Origin"), head_str(req, "Host"));

    if path == "/api/web-auth" && *req.method() == Method::Post {
        if !csrf {
            return Err(with_web_headers(forbidden()));
        }
        let peer = peer_rate_key(req);
        let is_https = peer_is_loopback(req) && head_str(req, "X-Forwarded-Proto").eq_ignore_ascii_case("https");
        let submitted = body_json(req, 4_096)["token"].as_str().unwrap_or("").trim().to_string();
        return Err(match check_web_token(ws, &peer, &submitted) {
            TokenCheck::Ok => make_session_cookie(json_ok(), is_https),
            TokenCheck::Limited => rate_err(),
            TokenCheck::Bad => with_web_headers(refuse(401, "That token did not match.")),
        });
    }
    if path == "/api/web-signout" && *req.method() == Method::Post {
        if !token_ok && !(cookie_ok && csrf) {
            return Err(with_web_headers(forbidden()));
        }
        ws.revoke_session(crate::web_ui::cookie_value_str(head_str(req, "Cookie"), crate::web_ui::COOKIE_NAME));
        let is_https = peer_is_loopback(req) && head_str(req, "X-Forwarded-Proto").eq_ignore_ascii_case("https");
        return Err(with_web_headers(json_ok()).with_header(header("Set-Cookie", &crate::web_ui::WebState::clear_session_cookie(is_https))));
    }
    if is_read && path == "/favicon.ico" {
        let (code, body) = fs::read(PATHS.kit.join("ui").join("logo.png")).map_or((204, Vec::new()), |b| (200, b));
        return Err(with_web_headers(reply(code, body, "image/png")));
    }
    if *req.method() == Method::Get && path == "/" {
        if let Some(qtok) = rc::query_param(url, "t") {
            let cross_site_sub = head_str(req, "Sec-Fetch-Site").eq_ignore_ascii_case("cross-site")
                && !head_str(req, "Sec-Fetch-Mode").eq_ignore_ascii_case("navigate");
            if cross_site_sub {
                return Err(login_reply(401, None));
            }
            let peer = peer_rate_key(req);
            let is_https = peer_is_loopback(req) && head_str(req, "X-Forwarded-Proto").eq_ignore_ascii_case("https");
            return Err(match check_web_token(ws, &peer, qtok) {
                TokenCheck::Ok => make_session_cookie(
                    Response::from_data(Vec::new()).with_status_code(302).with_header(header("Location", "/")).with_header(header("Cache-Control", "no-store")),
                    is_https,
                ),
                TokenCheck::Limited => login_reply(429, Some(RATE_LIMIT_MSG)),
                TokenCheck::Bad => login_reply(401, Some("That sign-in link expired or did not match.")),
            });
        }
        if !token_ok && !cookie_ok {
            return Err(login_reply(200, None));
        }
    }

    if (is_read && path == "/logo.png") || token_ok || (cookie_ok && (is_read || csrf)) {
        Ok(())
    } else if cookie_ok {
        Err(with_web_headers(forbidden()))
    } else {
        Err(web_auth_required())
    }
}

static FRIDAE_LOG_PATH: std::sync::LazyLock<Option<PathBuf>> =
    std::sync::LazyLock::new(|| std::env::var_os("FRIDAE_LOG").filter(|v| !v.is_empty()).map(PathBuf::from));

fn handle_with_web(mut req: Request, token: &str, web: Option<&crate::web_ui::WebState>, allow_mcp: bool) {
    let url = req.url().to_string();
    let path = url.split('?').next().unwrap_or("/").to_string();
    if let Some(log) = FRIDAE_LOG_PATH.as_ref() && let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(log) {
        let _ = std::io::Write::write_fmt(&mut f, format_args!("{} {} {}\n", req.method(), path, head_str(&req, "User-Agent").contains("Edg")));
    }
    if path == "/mcp" {
        if !allow_mcp || !is_local(&req) || !peer_is_loopback(&req) { let _ = req.respond(forbidden()); return; }
        return crate::app_mcp::http::serve(req);
    }
    if *req.method()==Method::Get && path=="/.well-known/fridae-elevenlabs.json" {
        let _=req.respond(crate::shorts_login::metadata().map(send_json).unwrap_or_else(not_found));
        return;
    }
    if *req.method()==Method::Get && path=="/shorts/callback" {
        let code=if qp(&url,"error").is_empty(){qp(&url,"code")}else{String::new()};
        let ok=crate::shorts_login::callback(&qp(&url,"state"),&code);
        let msg=if ok{"Connected to Fridae. You can close this page."}else{"Sign-in did not finish. Return to Fridae to try again."};
        let _=req.respond(reply(if ok{200}else{400},msg.as_bytes().to_vec(),"text/plain; charset=utf-8")
            .with_header(header("Referrer-Policy","no-referrer")).with_header(header("Content-Security-Policy","default-src 'none'")));
        return;
    }
    if *req.method() == Method::Post && let Some(hook_id) = path.strip_prefix("/api/hooks/in/") {
        let resp = handle_webhook(&mut req, hook_id, web);
        let _ = req.respond(resp);
        return;
    }

    let (is_read, x_token) = (matches!(*req.method(), Method::Get | Method::Head), head(&req, "X-Token"));
    let allowed = if let Some(ws) = web {
        match authorize_web(&mut req, &url, &path, is_read, &x_token, ws) {
            Ok(()) => true,
            Err(resp) => { let _ = req.respond(resp); return; }
        }
    } else {
        let open_file = is_read && (path.starts_with("/fonts/") || path.starts_with("/chunks/") || matches!(path.as_str(), "/logo.png" | "/app.js" | "/app.css" | "/graph3d.js" | "/themes.js"));
        let given = if !x_token.is_empty() { x_token.as_str() } else { rc::query_param(&url, "t").unwrap_or("") };
        is_local(&req) && (open_file || rc::same(given, token))
    };

    if allowed {
        if path.starts_with("/m/") { return crate::remote_client::serve(req, &url); }
        if *req.method() == Method::Get && path == "/api/events/stream" { return serve_events_stream(req, &url, web.is_some()); }
        if *req.method() == Method::Get && path == "/api/remote/events/stream" {
            let cursors = rc::query_param(&url, "cursors").map(|v| rc::unescape_url(v, false));
            return crate::remote_client::serve_events_stream(req, cursors.as_deref(), web.is_some());
        }
        if is_read && (path == "/api/ui-sync/file" || path == "/api/dev-releases/file") {
            let head_only = *req.method() == Method::Head;
            let found = if path == "/api/ui-sync/file" {
                crate::ui_sync::file_for_api(&qp(&url, "path"))
            } else {
                update::dev_release_file(&qp(&url, "name"))
            };
            if let Some(file_path) = found {
                let resp = send_file_stream(file_path, head_str(&req, "If-None-Match"), "", "", "", "no-store", false, false, head_only);
                let _ = req.respond(with_web_stream_headers(resp, web.is_some()));
            } else {
                let _ = req.respond(if web.is_some() { with_web_headers(not_found()) } else { not_found() });
            }
            return;
        }
        if is_read && !path.starts_with("/api/") {
            let head_only = *req.method() == Method::Head;
            if path.starts_with("/media/")
                && let Some(resp) = serve_media(&path, head_str(&req, "Range"), head_str(&req, "If-Range"), head_only)
            {
                let _ = req.respond(with_web_stream_headers(resp, web.is_some()));
                return;
            }
            if let Some((file_path, cache_ctl, sandbox, as_attachment)) = resolve_static_file(&path) {
                let resp = send_file_stream(
                    file_path,
                    head_str(&req, "If-None-Match"),
                    head_str(&req, "Accept-Encoding"),
                    head_str(&req, "Range"),
                    head_str(&req, "If-Range"),
                    cache_ctl,
                    sandbox,
                    as_attachment,
                    head_only,
                );
                let _ = req.respond(with_web_stream_headers(resp, web.is_some()));
                return;
            }
            if path.starts_with("/chunks/") || path.starts_with("/img/") || path.starts_with("/att/") {
                let _ = req.respond(if web.is_some() { with_web_headers(not_found()) } else { not_found() });
                return;
            }
        }
    }
    let remote_dev = if web.is_none() { head(&req, "X-Remote-Device") } else { String::new() };
    let remote_dev_opt = (!remote_dev.is_empty()).then_some(remote_dev.as_str());
    let mut resp = if !allowed {
        forbidden()
    } else if *req.method() == Method::Post && path == "/api/attach/chunk" {
        let id = qp(&url, "id");
        let offset = qp(&url, "offset").parse::<u64>();
        let val = match offset {
            Ok(off) => match attach::write_upload_chunk(&id, off, req.as_reader()) {
                Ok(v) => v,
                Err(e) => json!({"ok": false, "error": e}),
            },
            Err(_) => json!({"ok": false, "error": "Invalid chunk offset."}),
        };
        send_json(val)
    } else if *req.method() == Method::Post && path == "/api/attach" && head_str(&req, "Content-Type").to_ascii_lowercase().starts_with("application/octet-stream") {
        let fname = qp(&url, "filename");
        let fname_opt = (!fname.is_empty()).then_some(fname.as_str());
        let val = match attach::save_stream(req.as_reader(), fname_opt, None) {
            Ok(v) => v,
            Err(e) => json!({"ok": false, "url": null, "error": e}),
        };
        send_json(val)
    } else if *req.method() == Method::Post && path == "/api/transcribe" && !head_str(&req, "Content-Type").to_ascii_lowercase().starts_with("application/json") {
        let mut audio = Vec::new();
        let _ = req.as_reader().take(25_000_000).read_to_end(&mut audio);
        let ct = head_str(&req, "Content-Type").to_string();
        send_json(transcribe_audio_clip(&audio, &ct))
    } else if path.starts_with("/api/chat-relay/") {
        match *req.method() {
            Method::Get => send_json(crate::chat_relay::api_get(&path, &url, remote_dev_opt)),
            Method::Post => { let body = body_json(&mut req, body_limit(&path)); send_json(crate::chat_relay::api_post(&path, &body, remote_dev_opt)) }
            _ => not_found(),
        }
    } else {
        match *req.method() {
            Method::Get => get(&path, &url),
            Method::Head => {
                let r = get(&path, &url);
                r.headers().to_vec().into_iter().fold(Response::from_data(Vec::new()).with_status_code(r.status_code().0), Response::with_header)
            }
            Method::Post => { let body = body_json(&mut req, body_limit(&path)); post(&path, body) }
            _ => not_found(),
        }
    };
    if web.is_some() { resp = with_web_headers(resp); }
    // Dynamic JSON that is large enough to pay for it goes out gzipped when the client asks, with no extra
    // copy for the small replies (the common case).
    resp = gzip_reply(resp, head_str(&req, "Accept-Encoding"));
    let _ = req.respond(resp);
}

/// The most a POST's body may be: room for a file only on the routes that take one (an attachment, a picture for a
/// texture request, a piece of a project being copied, a chat moved here with its pictures); every other route takes
/// settings and words, and reading more than that would only hold memory.
fn body_limit(path: &str) -> u64 {
    if matches!(path, "/api/attach" | "/api/texture" | "/api/project-copy" | "/api/chat-move" | "/api/transcribe") { 64_000_000 }
    else if path == "/api/attach/finish" { 16_000_000 }
    else { 4_000_000 }
}

/// Optional server-side audio transcription fallback (uses local `whisper-cli` / `whisper` if installed).
fn transcribe_audio_clip(audio: &[u8], content_type: &str) -> Value {
    if audio.is_empty() { return json!({"ok": false, "error": "No audio recorded."}); }
    let ext = if content_type.contains("ogg") { "ogg" }
        else if content_type.contains("mp4") || content_type.contains("m4a") { "m4a" }
        else if content_type.contains("wav") { "wav" }
        else { "webm" };
    let tmp = std::env::temp_dir().join(format!("fridae-voice-{}.{}", paths::random_hex(2), ext));
    if fs::write(&tmp, audio).is_err() {
        return json!({"ok": false, "error": "Could not buffer voice clip."});
    }
    let out_dir = std::env::temp_dir().join(format!("fridae-voice-out-{}", paths::random_hex(2)));
    let _ = fs::create_dir_all(&out_dir);
    let mut cmd = std::process::Command::new("whisper");
    paths::quiet(&mut cmd);
    cmd.args([tmp.to_str().unwrap_or(""), "--model", "base", "--output_format", "txt", "--output_dir", out_dir.to_str().unwrap_or("")]);
    let result = match paths::Start::run_output(&mut cmd) {
        Ok(o) if o.status.success() => {
            let stem = tmp.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            let txt = fs::read_to_string(out_dir.join(format!("{stem}.txt"))).unwrap_or_default().trim().to_string();
            json!({"ok": true, "text": txt})
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            json!({"ok": false, "error": "No local whisper binary installed; use Chrome, Edge, or Safari for built-in voice control."})
        }
        _ => json!({"ok": false, "error": "Local whisper transcription failed."}),
    };
    let _ = fs::remove_file(&tmp);
    let _ = fs::remove_dir_all(&out_dir);
    result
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
    fn drop(&mut self) { SERVING.fetch_sub(1, std::sync::atomic::Ordering::SeqCst); }
}

/// The local server's port and this run's page token, for remote control's listener, which hands a paired computer's
/// requests to this server as the page's own (`remote_host`).
static LOCAL: std::sync::OnceLock<(u16, String)> = std::sync::OnceLock::new();
static WEB: std::sync::OnceLock<Arc<crate::web_ui::WebState>> = std::sync::OnceLock::new();
static SERVERS: Mutex<Vec<Arc<Server>>> = Mutex::new(Vec::new());

/// Unblock all HTTP accept loops immediately on shutdown and wait up to 3s for in-flight requests to drain.
pub fn begin_shutdown() {
    let list = std::mem::take(&mut *SERVERS.lock().unwrap_or_else(|e| e.into_inner()));
    list.iter().for_each(|srv| srv.unblock());
    if list.is_empty() { return; }
    let deadline = Instant::now() + Duration::from_secs(3);
    while SERVING.load(std::sync::atomic::Ordering::SeqCst) > 0 && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(25));
    }
}

pub fn local() -> Option<(u16, String)> { LOCAL.get().cloned() }
#[allow(dead_code)]
pub fn web_state() -> Option<Arc<crate::web_ui::WebState>> { WEB.get().cloned() }

/// Fixed-size worker pool for fast HTTP requests, avoiding per-request OS thread creation & glibc arena churn.
struct HttpPool {
    queue: Arc<(Mutex<std::collections::VecDeque<Box<dyn FnOnce() + Send>>>, std::sync::Condvar)>,
}

impl HttpPool {
    fn new(workers: usize) -> Self {
        let queue = Arc::new((Mutex::new(std::collections::VecDeque::<Box<dyn FnOnce() + Send>>::new()), std::sync::Condvar::new()));
        for i in 0..workers {
            let q = queue.clone();
            let _ = thread::Builder::new().name(format!("http-{i}")).stack_size(1024 * 1024).spawn(move || loop {
                let job = {
                    let mut g = q.0.lock().unwrap_or_else(|e| e.into_inner());
                    while g.is_empty() {
                        g = q.1.wait(g).unwrap_or_else(|e| e.into_inner());
                    }
                    g.pop_front()
                };
                if let Some(f) = job {
                    f();
                }
            });
        }
        Self { queue }
    }

    fn execute(&self, f: impl FnOnce() + Send + 'static) {
        let mut g = self.queue.0.lock().unwrap_or_else(|e| e.into_inner());
        g.push_back(Box::new(f));
        self.queue.1.notify_one();
    }
}

static HTTP_POOL: std::sync::LazyLock<HttpPool> = std::sync::LazyLock::new(|| {
    let workers = std::thread::available_parallelism().map(|n| n.get().clamp(8, 16)).unwrap_or(8);
    HttpPool::new(workers)
});

/// Routes that hold their thread for long: streams and long polls, and calls that wait on the network, a writer
/// model or the user (git push/pull and AI-written commits, GitHub, the skill marketplace, pairing with another
/// computer, the search index rebuild, pattern synthesis, the native file picker). They get their own thread, so a
/// few of them at once can't take every worker of the shared pool and stall status, send and stop for every chat.
fn is_long_lived_route(url: &str) -> bool {
    let path = url.split('?').next().unwrap_or("/");
    matches!(
        path,
        "/api/events/stream"
            | "/api/remote/events/stream"
            | "/api/events"
            | "/api/chat-relay/poll"
            | "/mcp"
            | "/api/git"
            | "/api/marketplace"
            | "/api/remote/discover"
            | "/api/remote/pair"
            | "/api/remote/ask"
            | "/api/remote/ask-wait"
            | "/api/rag/rebuild"
            | "/api/learning/synthesize"
            | "/api/pick-files"
            | "/api/chat-import"
            | "/api/chat-tree"
            | "/api/issues"
            | "/api/vault-sync"
            | "/api/official-plugins"
            | "/api/shorts/stats"
            | "/api/shorts/login"
            | "/shorts/callback"
    ) || path.starts_with("/m/")
        || path.starts_with("/api/github/")
}

fn spawn_accept_loop(server: Arc<Server>, token: String, web: Option<Arc<crate::web_ui::WebState>>, allow_mcp: bool) {
    SERVERS.lock().unwrap_or_else(|e| e.into_inner()).push(server.clone());
    thread::spawn(move || {
        // Fast requests reuse the bounded HTTP worker pool (zero thread-spawn churn); long-lived SSE/long-poll/proxy
        // connections run on dedicated threads capped by `MOST_AT_ONCE` so they never starve fast routes.
        while let Ok(req) = server.recv() {
            let Some(slot) = Busy::take() else { let _ = req.respond(Response::from_string("busy").with_status_code(503)); continue };
            let (token, web) = (token.clone(), web.clone());
            let long = is_long_lived_route(req.url());
            let task = move || { handle_with_web(req, &token, web.as_deref(), allow_mcp); drop(slot); };
            if long {
                thread::spawn(task);
            } else {
                HTTP_POOL.execute(task);
            }
        }
    });
}

fn bind_listener(host: std::net::IpAddr, explicit_port: Option<u16>) -> Result<(Arc<Server>, u16), String> {
    let bound = match explicit_port {
        Some(p) => TcpListener::bind((host, p)).map_err(|e| format!("Could not bind {host}:{p}: {e}"))?,
        None => TcpListener::bind((host, PAGE_PORT)).or_else(|_| TcpListener::bind((host, 0))).map_err(|e| format!("Could not bind {host}: {e}"))?,
    };
    rc::no_delay(&bound);
    let port = bound.local_addr().map(|a| a.port()).unwrap_or(0);
    let srv = Server::from_listener(bound, None).map_err(|e| format!("Could not serve on {host}:{port}: {e}"))?;
    Ok((Arc::new(srv), port))
}

/// Start serving; returns the address of the page for the window to open.
/// the page's own port, next to remote control's (47529, 47530); see start
pub const PAGE_PORT: u16 = 47528;

/// Start serving, optionally enabling the headless Linux web UI (`web_cfg`).
/// Guarantees `127.0.0.1` stays reachable for `remote_host` and `/mcp` even when `--web-host` targets a specific LAN IP.
pub fn start_with_web(token: String, web_cfg: Option<crate::web_ui::WebConfig>) -> Result<(String, Option<Arc<crate::web_ui::WebState>>), String> {
    crate::extensions::start();
    let loopback = std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
    let (primary, extra_web, local_port, web_out) = if let Some(cfg) = web_cfg.filter(|c| c.enabled) {
        // Always isolate internal loopback (`remote_host` + `/mcp`) onto a dedicated `127.0.0.1:0` listener
        // so `/mcp` is NEVER exposed on the web listener (even on `0.0.0.0` or behind a local TLS reverse proxy).
        let (internal, internal_port) = bind_listener(loopback, Some(0)).map_err(|e| format!("Could not open internal loopback port: {e}"))?;
        let (web_srv, web_port) = bind_listener(cfg.host, cfg.port)?;
        let ws = Arc::new(crate::web_ui::WebState::new(cfg.host, web_port, token.clone(), cfg.allowed_hosts));
        (internal, Some(web_srv), internal_port, Some(ws))
    } else {
        // one fixed port when it is free, so the page keeps one address from launch to launch: what it remembers on this
        // computer (text size, theme, the sidebar's width) is kept by the web view per address, and a new port each time
        // forgot it all at every start. Any free port when that one is taken (a second copy, or another program).
        let (srv, port) = bind_listener(loopback, None)?;
        (srv, None, port, None)
    };

    let _ = LOCAL.set((local_port, token.clone()));
    if let Some(ws) = &web_out {
        let _ = WEB.set(ws.clone());
    }
    let url = format!("http://127.0.0.1:{local_port}/?t={token}");
    let watchers: &[fn()] = if cfg!(feature = "window") {
        &[
            textures::watch, promo::watch, crate::shorts_publish::watch, crate::shorts_guides::watch, crate::limits::watch, crate::skills::upkeep_watch, || crate::skills::warm(None),
            || { let _ = crate::agy_fast::node_info(); }, agents::warm_gemini_standby, agents::ask_what_claude_knows,
        ]
    } else {
        // Headless server skips desktop-only Roblox Studio & clipboard polling threads,
        // while keeping promo/Shorts card & guide receipt watching active so LAN clients see updates live.
        &[
            promo::watch, crate::shorts_publish::watch, crate::shorts_guides::watch, crate::limits::watch, crate::skills::upkeep_watch, || crate::skills::warm(None),
            || { let _ = crate::agy_fast::node_info(); }, agents::warm_gemini_standby, agents::ask_what_claude_knows,
        ]
    };
    watchers.iter().for_each(|&w| { thread::spawn(w); });
    #[cfg(feature = "window")]
    plugin::start();
    crate::signin::start();
    const LOADERS: [(&str, fn()); 3] = [("chatgpt", codex::load_models), ("cursor", cursor::load_models), ("opencode", opencode::load_models)];
    let default_ai = paths::default_ai();
    for &(ai, load) in LOADERS.iter().filter(|(ai, _)| *ai == default_ai) {
        load();
        if ai == "opencode" {
            thread::spawn(opencode::warm);
        }
    }
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(10));
        if !agents::shutting() {
            LOADERS.iter().filter(|(ai, _)| *ai != default_ai).for_each(|(_, load)| load());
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
    fn calls_that_wait_long_get_their_own_thread_and_quick_ones_share_the_pool() {
        for url in ["/api/events/stream", "/api/events?after=3&wait=20", "/mcp", "/m/x", "/api/git", "/api/github/repos",
                    "/api/marketplace?refresh=1", "/api/remote/ask", "/api/remote/ask-wait", "/api/remote/pair",
                    "/api/remote/discover", "/api/rag/rebuild", "/api/learning/synthesize", "/api/pick-files"] {
            assert!(is_long_lived_route(url), "{url}");
        }
        for url in ["/api/status", "/api/send", "/api/stop", "/api/history?id=c1", "/api/settings-start", "/api/remote/machines"] {
            assert!(!is_long_lived_route(url), "{url}");
        }
    }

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

        // Updating the file invalidates GZIP_CACHE and serves the new bytes.
        let big2 = "console.log('fridae updated');\n".repeat(125);
        fs::write(&js, big2.as_bytes()).unwrap();
        let resp2 = send_file_stream(js.clone(), "", "gzip", "", "", "no-cache", false, false, false);
        let mut gz2 = Vec::new();
        resp2.into_reader().read_to_end(&mut gz2).unwrap();
        let mut dec2 = String::new();
        flate2::read::GzDecoder::new(&gz2[..]).read_to_string(&mut dec2).unwrap();
        assert_eq!(dec2, big2);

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
    fn large_json_replies_gzip_only_when_the_request_accepts_it() {
        let big = json!({"chats": (0..200).map(|i| json!({"id": format!("c{i}"), "name": format!("Chat number {i}"), "project": "/tmp/p"})).collect::<Vec<_>>()});
        let plain = serde_json::to_vec(&big).unwrap();
        assert!(plain.len() >= GZIP_MIN);

        let resp = gzip_reply(reply(200, plain.clone(), "application/json"), "gzip, deflate");
        assert!(resp.headers().iter().any(|h| h.field.equiv("Content-Encoding") && h.value.as_str() == "gzip"));
        assert!(resp.headers().iter().any(|h| h.field.equiv("Vary") && h.value.as_str() == "Accept-Encoding"));
        let mut gz = Vec::new();
        resp.into_reader().read_to_end(&mut gz).unwrap();
        assert!(gz.len() < plain.len(), "gzip shrinks repetitive JSON");
        let mut decoded = Vec::new();
        flate2::read::GzDecoder::new(&gz[..]).read_to_end(&mut decoded).unwrap();
        assert_eq!(decoded, plain);

        let resp = gzip_reply(reply(200, plain.clone(), "application/json"), "");
        assert!(!resp.headers().iter().any(|h| h.field.equiv("Content-Encoding")));
        assert!(!resp.headers().iter().any(|h| h.field.equiv("Vary")));
        let mut body = Vec::new();
        resp.into_reader().read_to_end(&mut body).unwrap();
        assert_eq!(body, plain);

        // Small replies are never compressed, even when gzip is accepted.
        let small = serde_json::to_vec(&json!({"ok": true})).unwrap();
        let resp = gzip_reply(reply(200, small.clone(), "application/json"), "gzip");
        assert!(!resp.headers().iter().any(|h| h.field.equiv("Content-Encoding")));
        let mut body = Vec::new();
        resp.into_reader().read_to_end(&mut body).unwrap();
        assert_eq!(body, small);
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

fn retired_browser_request(body: &Value) -> bool {
    body["architect"] == true || body["model"].as_str().is_some_and(|m| m.starts_with("web:") || m.starts_with("gemini-web/"))
}

#[test]
fn retired_browser_requests_cannot_start_a_native_cli() {
    assert!(retired_browser_request(&json!({"model":"web:neon"})));
    assert!(retired_browser_request(&json!({"architect":true})));
    assert!(!retired_browser_request(&json!({"model":"gemini-4-neon-high"})));
    assert!(!retired_browser_request(&json!({})));
}
