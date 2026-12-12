//! Files the user pastes, drops or picks, and pictures shown in the chat.

use std::{
    collections::HashMap, fs, io::{Cursor, Read, Seek, SeekFrom, Write}, path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, atomic::{AtomicUsize, Ordering}},
    time::{Duration, Instant, SystemTime},
};

use base64::Engine;
use regex::Regex;
use serde_json::{Value, json};

use crate::paths;

/// Maximum attachment size (10 GB) — creative workflows routinely handle huge stems, renders, PSDs, and videos.
pub const MAX_BYTES: u64 = 10_000_000_000;
/// Preferred chunk size for streamed uploads (8 MB — stays well under paired remote 64 MB proxy limits).
pub const CHUNK_BYTES: usize = 8 * 1024 * 1024;
const CHUNK_MAX: u64 = 32 * 1024 * 1024;
/// Upper bound for in-memory image decoding or Office XML extraction (64 MB); larger files stream straight to disk.
const MAX_INLINE_DECODE: u64 = 64_000_000;
const MAX_PREVIEW_BYTES: usize = 12 * 1024 * 1024;
const MAX_ACTIVE_UPLOADS: usize = 64;
const STALE_UPLOAD_SECS: u64 = 7_200;
const IMAGE_EXT: [&str; 9] = [".png", ".jpg", ".jpeg", ".webp", ".bmp", ".gif", ".tga", ".tif", ".tiff"];
const BROWSER_IMAGE_EXT: [&str; 6] = [".png", ".jpg", ".jpeg", ".webp", ".bmp", ".gif"];
const OFFICE_EXT: [&str; 5] = [".docx", ".pptx", ".xlsx", ".odt", ".rtf"];
const UNPACKED_MAX: u64 = 200_000_000;
const TOO_BIG_UNPACKED: &str = "it unpacks to far more than a document holds";
const MOST_PICTURES: usize = 8;

/// Saved attachment metadata passed to the agent.
#[derive(Clone)]
pub struct Info { pub name: String, pub kind: String, pub label: String, pub read: String, pub note: String }

struct UploadSession {
    path: PathBuf,
    filename: Option<String>,
    written: u64,
    total: Option<u64>,
    created: Instant,
    io_lock: Arc<Mutex<()>>,
}

static ATT: Mutex<Option<HashMap<String, Info>>> = Mutex::new(None);
static UPLOADS: LazyLock<Mutex<HashMap<String, UploadSession>>> = LazyLock::new(Default::default);
static COUNT: AtomicUsize = AtomicUsize::new(0);
static IMG_COUNT: AtomicUsize = AtomicUsize::new(0);

fn remember(info: &Info) { ATT.lock().unwrap().get_or_insert_with(HashMap::new).insert(info.name.clone(), info.clone()); }

fn human_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB { format!("{:.2} GB", b / GB) }
    else if b >= MB { format!("{:.1} MB", b / MB) }
    else if b >= KB { format!("{:.0} KB", b / KB) }
    else { format!("{bytes} B") }
}

fn valid_upload_id(id: &str) -> bool {
    (8..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn prune_stale_uploads(dir: &Path) {
    let now = Instant::now();
    let stale_paths: Vec<PathBuf> = {
        let mut map = UPLOADS.lock().unwrap();
        let dead: Vec<String> = map.iter()
            .filter(|(_, s)| now.duration_since(s.created) > Duration::from_secs(STALE_UPLOAD_SECS))
            .map(|(k, _)| k.clone())
            .collect();
        dead.into_iter().filter_map(|k| map.remove(&k).map(|s| s.path)).collect()
    };
    for p in stale_paths { let _ = fs::remove_file(p); }
    if let Ok(entries) = fs::read_dir(dir) {
        let cutoff = SystemTime::now().checked_sub(Duration::from_secs(STALE_UPLOAD_SECS));
        for e in entries.flatten() {
            let name = e.file_name();
            let s = name.to_string_lossy();
            if s.starts_with(".up-") && s.ends_with(".part")
                && let Some(cut) = cutoff
                && e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t < cut)
            {
                let _ = fs::remove_file(e.path());
            }
        }
    }
}

/// Details of a saved attachment, if the file is still a regular file inside `work/attachments`.
pub fn info(name: &str) -> Option<Info> {
    let mut parts = std::path::Path::new(name).components();
    if !matches!((parts.next(), parts.next()), (Some(std::path::Component::Normal(_)), None)) || name.contains(['/', '\\']) {
        return None;
    }
    let path = paths::work("attachments").join(name);
    if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) { return None; }
    if let Some(i) = ATT.lock().unwrap().as_ref().and_then(|m| m.get(name).cloned()) { return Some(i); }
    if name.ends_with(VOICE_SUFFIX) {
        return Some(voice_info(name, &path));
    }
    let lower = name.to_lowercase();
    let kind = if BROWSER_IMAGE_EXT.iter().any(|e| lower.ends_with(e)) { "image" } else { "doc" };
    Some(Info { name: name.into(), kind: kind.into(), label: name.into(), read: path.display().to_string(), note: "file".into() })
}

/// Decode a base64 string or `data:` URL into non-empty bytes.
pub fn decode(data: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(data.rsplit(',').next().unwrap_or("").trim()).ok().filter(|b| !b.is_empty())
}

fn write_chat_png(img: &image::DynamicImage, rgba: bool) -> Option<String> {
    let dir = paths::work("chat-images");
    fs::create_dir_all(&dir).ok()?;
    let name = format!("{}-{:03}.png", paths::stamp(), IMG_COUNT.fetch_add(1, Ordering::SeqCst) + 1);
    let path = dir.join(&name);
    if rgba { img.to_rgba8().save(path).ok()? } else { img.save(path).ok()? };
    Some(format!("/img/{name}"))
}

/// Write an image to `work/chat-images` and return its `/img/...` URL.
pub fn save_chat_image(bytes: &[u8]) -> Option<String> { write_chat_png(&image::load_from_memory(bytes).ok()?, false) }
pub fn save_chat_image_b64(data: &str) -> Option<String> { save_chat_image(&decode(data)?) }

/// Snapshot local Markdown images and explicitly linked project downloads referenced in `text` (up to `MOST_PICTURES`) into `chat-images`.
pub fn pictures_in(text: &str, workspace: Option<&std::path::Path>) -> serde_json::Map<String, Value> {
    static PIC_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"!?\[(?:\\.|[^\]\\])*\]\((?:<([^>\n]+)>|([^)\s]+))\)").unwrap());
    let mut out = serde_json::Map::new();
    if !text.contains("[") { return out; }
    for c in PIC_RE.captures_iter(text) {
        if out.len() >= MOST_PICTURES { break; }
        let Some(raw) = c.get(1).or_else(|| c.get(2)).map(|m| m.as_str().trim()) else { continue };
        if out.contains_key(raw) { continue; }
        let image = c[0].starts_with('!');
        let url = if image {
            local_picture(raw).and_then(|p| copy_picture(&p, workspace)).or_else(|| {
                let path = project_output(raw, workspace)?;
                let local = path.to_str()?;
                let lower = local.to_lowercase();
                if !IMAGE_EXT.iter().any(|e| lower.ends_with(e)) { return None; }
                copy_picture(local, workspace)
            })
        } else if raw.starts_with("attachment:") || raw.to_ascii_lowercase().ends_with(".pdf") {
            snapshot_output(raw, workspace)
        } else { None };
        if let Some(url) = url {
            out.insert(raw.to_string(), json!(url));
        }
    }
    out
}

// Resolve on the producing computer. Clients receive only opaque attachment IDs.
fn project_output(raw: &str, workspace: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
    let root = workspace?.canonicalize().ok()?;
    let name = percent_decoded(raw.strip_prefix("attachment:").unwrap_or(raw));
    if name.starts_with("//") || name.starts_with(r"\\") { return None; }
    let path = std::path::Path::new(&name);
    if path.components().any(|c| matches!(c, std::path::Component::ParentDir)) { return None; }
    let full = workspace?.join(path);
    if !paths::on_local_disk(full.to_str()?) { return None; }
    let canon = allowed_picture_path(full.to_str()?, Some(&root))?;
    let rel = canon.strip_prefix(&root).ok()?;
    if rel.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')) { return None; }
    Some(canon)
}

/// A project file offered for download (`attachment:` link) is copied whole, so it keeps the 30 MB ceiling the AIs are told.
const SNAPSHOT_MAX: usize = 30_000_000;

fn snapshot_output(raw: &str, workspace: Option<&std::path::Path>) -> Option<String> {
    let src = project_output(raw, workspace)?;
    let meta = fs::metadata(&src).ok()?;
    if !meta.is_file() || meta.len() > SNAPSHOT_MAX as u64 { return None; }
    let dir = paths::work("attachments");
    fs::create_dir_all(&dir).ok()?;
    let ext = src.extension().and_then(|s| s.to_str()).filter(|s| s.len() <= 16 && s.bytes().all(|b| b.is_ascii_alphanumeric()));
    let mut id = paths::random_hex(2);
    if let Some(ext) = ext { id.push('.'); id.push_str(ext); }
    let mut data = Vec::new();
    fs::File::open(src).ok()?.take(SNAPSHOT_MAX as u64 + 1).read_to_end(&mut data).ok()?;
    if data.len() > SNAPSHOT_MAX { return None; }
    fs::write(dir.join(&id), data).ok()?;
    Some(format!("/att/{id}"))
}

fn local_picture(raw: &str) -> Option<String> {
    let mut u = raw;
    if let Some(rest) = u.strip_prefix("file://").or_else(|| u.strip_prefix("FILE://")) {
        u = rest.strip_prefix("localhost").unwrap_or(rest);
        if !u.starts_with('/') { return None; }
    }
    let mut path = percent_decoded(u.split(['?', '#']).next().unwrap_or(""));
    if path.len() > 3 && path.starts_with('/') && path.as_bytes()[1].is_ascii_alphabetic() && &path[2..3] == ":" {
        path.remove(0);
    }
    let lower = path.to_lowercase();
    (IMAGE_EXT.iter().any(|e| lower.ends_with(e)) && paths::on_local_disk(&path)).then_some(path)
}

fn percent_decoded(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::with_capacity(s.len()), 0);
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%' && i + 2 < b.len() && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn allowed_picture_path(path: &str, workspace: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
    let canon = fs::canonicalize(path).ok()?;
    for secret in paths::app_secrets() {
        if canon.starts_with(&secret) || fs::canonicalize(&secret).is_ok_and(|sc| canon.starts_with(&sc)) { return None; }
    }
    let allowed = workspace.into_iter().map(std::path::Path::to_path_buf)
        .chain(std::iter::once(paths::PATHS.work.clone()))
        .chain(["attachments", "chat-images", "shots", "renders", "tool-output"].into_iter().map(paths::work))
        .filter_map(|p| fs::canonicalize(p).ok())
        .any(|r| canon.starts_with(r));
    allowed.then_some(canon)
}

fn copy_picture(path: &str, workspace: Option<&std::path::Path>) -> Option<String> {
    let canon = allowed_picture_path(path, workspace)?;
    fs::metadata(&canon).ok().filter(|m| m.is_file() && m.len() <= MAX_INLINE_DECODE)?;
    let mut img = image::load_from_memory(&fs::read(&canon).ok()?).ok()?;
    if img.width().max(img.height()) > 2400 { img = img.thumbnail(2400, 2400); }
    write_chat_png(&img, true)
}

/// Start a streamed chunked upload session for a file of any size up to `MAX_BYTES` (10 GB).
pub fn begin_upload(filename: Option<&str>, total_bytes: Option<u64>) -> Result<Value, String> {
    if let Some(n) = total_bytes {
        if n == 0 { return Err("File is empty.".into()); }
        if n > MAX_BYTES { return Err(format!("File exceeds the {} limit.", human_size(MAX_BYTES))); }
    }
    let dir = paths::work("attachments");
    fs::create_dir_all(&dir).map_err(|e| format!("Could not prepare attachments folder: {e}"))?;
    prune_stale_uploads(&dir);
    let mut map = UPLOADS.lock().unwrap();
    if map.len() >= MAX_ACTIVE_UPLOADS {
        return Err("Too many uploads in progress at once. Wait a moment and try again.".into());
    }
    let id = paths::random_hex(2);
    let part = dir.join(format!(".up-{id}.part"));
    fs::File::create(&part).map_err(|e| format!("Could not create upload file: {e}"))?;
    let clean_name = filename.map(|f| paths::base_name(f).trim().to_string()).filter(|f| !f.is_empty());
    map.insert(id.clone(), UploadSession {
        path: part,
        filename: clean_name,
        written: 0,
        total: total_bytes,
        created: Instant::now(),
        io_lock: Arc::new(Mutex::new(())),
    });
    Ok(json!({ "ok": true, "id": id, "chunk_bytes": CHUNK_BYTES, "max_bytes": MAX_BYTES }))
}

/// Append the next raw binary chunk to an in-progress upload session in O(1) RAM.
pub fn write_upload_chunk(id: &str, offset: u64, reader: &mut dyn Read) -> Result<Value, String> {
    if !valid_upload_id(id) { return Err("Invalid upload id.".into()); }
    let (path, io_lock, expected_offset, total_cap) = {
        let map = UPLOADS.lock().unwrap();
        let Some(s) = map.get(id) else { return Err("Upload session not found or expired.".into()); };
        (s.path.clone(), Arc::clone(&s.io_lock), s.written, s.total)
    };
    let _guard = io_lock.lock().unwrap();
    {
        let map = UPLOADS.lock().unwrap();
        let Some(s) = map.get(id) else { return Err("Upload session not found or expired.".into()); };
        if s.written != offset {
            return Err(format!("Chunk offset mismatch: expected {}, got {offset}.", s.written));
        }
    }
    let mut file = fs::OpenOptions::new().write(true).open(&path).map_err(|e| format!("Could not open upload file: {e}"))?;
    file.seek(SeekFrom::Start(offset)).map_err(|e| format!("Could not seek upload file: {e}"))?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut added: u64 = 0;
    let remaining_total = MAX_BYTES.saturating_sub(expected_offset);
    let max_this_chunk = CHUNK_MAX.min(remaining_total);
    loop {
        let n = reader.read(&mut buf).map_err(|e| format!("Upload read failed: {e}"))?;
        if n == 0 { break; }
        added = added.saturating_add(n as u64);
        if added > max_this_chunk {
            return Err("Chunk exceeded maximum allowed size.".into());
        }
        if let Some(t) = total_cap && expected_offset + added > t + 1024 {
            return Err("Upload exceeded declared file size.".into());
        }
        file.write_all(&buf[..n]).map_err(|e| format!("Could not write upload chunk: {e}"))?;
    }
    let new_written = expected_offset + added;
    {
        let mut map = UPLOADS.lock().unwrap();
        if let Some(s) = map.get_mut(id) { s.written = new_written; }
        else { return Err("Upload was cancelled.".into()); }
    }
    Ok(json!({ "ok": true, "written": new_written }))
}

/// Cancel an in-progress upload session and remove its temporary file.
pub fn abort_upload(id: &str) {
    if !valid_upload_id(id) { return; }
    let removed = UPLOADS.lock().unwrap().remove(id);
    if let Some(s) = removed {
        let _guard = s.io_lock.lock().unwrap();
        let _ = fs::remove_file(&s.path);
    }
}

/// Complete a chunked upload, atomically promoting its `.part` file into `work/attachments/`.
pub fn finish_upload(id: &str, preview_b64: Option<&str>) -> Result<Value, String> {
    if !valid_upload_id(id) { return Err("Invalid upload id.".into()); }
    let session = UPLOADS.lock().unwrap().remove(id).ok_or_else(|| "Upload session not found or expired.".to_string())?;
    let _guard = session.io_lock.lock().unwrap();
    let res = finalize_part(&session.path, session.filename.as_deref(), preview_b64);
    if res.is_err() { let _ = fs::remove_file(&session.path); }
    res
}

/// Stream a raw binary upload directly to disk in 256 KB chunks and finalize it.
pub fn save_stream(reader: &mut dyn Read, filename: Option<&str>, preview_b64: Option<&str>) -> Result<Value, String> {
    let dir = paths::work("attachments");
    fs::create_dir_all(&dir).map_err(|e| format!("Could not prepare attachments folder: {e}"))?;
    prune_stale_uploads(&dir);
    let part = dir.join(format!(".up-{}-{}.part", paths::stamp(), paths::random_hex(2)));
    let copy_res = (|| -> Result<u64, String> {
        let mut file = fs::File::create(&part).map_err(|e| format!("Could not create attachment file: {e}"))?;
        let mut buf = vec![0u8; 256 * 1024];
        let mut total: u64 = 0;
        loop {
            let n = reader.read(&mut buf).map_err(|e| format!("Upload read failed: {e}"))?;
            if n == 0 { break; }
            total = total.saturating_add(n as u64);
            if total > MAX_BYTES {
                return Err(format!("File exceeds the {} limit.", human_size(MAX_BYTES)));
            }
            file.write_all(&buf[..n]).map_err(|e| format!("Could not write attachment: {e}"))?;
        }
        Ok(total)
    })();
    match copy_res {
        Ok(0) => { let _ = fs::remove_file(&part); Err("File is empty.".into()) }
        Ok(_) => {
            let res = finalize_part(&part, filename, preview_b64);
            if res.is_err() { let _ = fs::remove_file(&part); }
            res
        }
        Err(e) => { let _ = fs::remove_file(&part); Err(e) }
    }
}

/// Store a pasted, dropped or picked base64 attachment. Returns `{"name", "kind", "label"}`.
pub fn save_attachment(data: &str, filename: Option<&str>) -> Option<Value> { save_raw(decode(data)?, filename) }

const VOICE_SUFFIX: &str = "-voice.wav";
pub const VOICE_LABEL: &str = "Voice message";

fn voice_info(name: &str, path: &std::path::Path) -> Info {
    Info { name: name.into(), kind: "voice".into(), label: VOICE_LABEL.into(), read: path.display().to_string(), note: "voice message".into() }
}

/// Keep a voice message's WAV recording (base64 or a `data:` URL) as an attachment of its own kind: played back in the
/// chat, never read by the AI (its words go in the message).
pub fn save_voice(data: &str) -> Option<Value> {
    let raw = decode(data).filter(|r| r.len() <= 64_000_000 && r.starts_with(b"RIFF"))?;
    let dir = paths::work("attachments");
    fs::create_dir_all(&dir).ok()?;
    let name = format!("{}-{:02}{VOICE_SUFFIX}", paths::stamp(), COUNT.fetch_add(1, Ordering::SeqCst) + 1);
    let path = dir.join(&name);
    fs::write(&path, &raw).ok()?;
    remember(&voice_info(&name, &path));
    Some(json!({"name": name, "kind": "voice", "label": VOICE_LABEL}))
}

/// Attach a local file path dropped on the window (streamed copy, supports up to 10 GB in O(1) RAM).
#[cfg_attr(windows, allow(dead_code))]
pub fn attach_path(path: &std::path::Path) -> Value {
    let label = paths::base_name(&path.display().to_string());
    let refuse = |why: &str| json!({"ok": false, "label": label, "error": why});
    let len = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if len == 0 { return refuse(&format!("Could not attach {label}.")); }
    if len > MAX_BYTES { return refuse(&format!("{label} is over {}.", human_size(MAX_BYTES))); }
    let dir = paths::work("attachments");
    if fs::create_dir_all(&dir).is_err() { return refuse(&format!("Could not attach {label}.")); }
    let part = dir.join(format!(".up-{}-{}.part", paths::stamp(), paths::random_hex(2)));
    if fs::copy(path, &part).is_err() {
        let _ = fs::remove_file(&part);
        return refuse(&format!("Could not attach {label}."));
    }
    match finalize_part(&part, Some(&label), None) {
        Ok(mut got) => { got["ok"] = json!(true); got }
        Err(why) => { let _ = fs::remove_file(&part); refuse(&why) }
    }
}

fn safe_filename(label: &str) -> String {
    static SAFE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^A-Za-z0-9._ -]+").unwrap());
    let safe = SAFE_RE.replace_all(label, "_");
    let safe: String = safe.chars().rev().take(80).collect::<Vec<_>>().into_iter().rev().collect();
    if safe.is_empty() { "file".to_string() } else { safe }
}

fn save_vision_preview(dir: &Path, stamp: &str, preview_b64: &str) -> Option<(String, PathBuf)> {
    let raw = decode(preview_b64)?;
    if raw.len() > MAX_PREVIEW_BYTES { return None; }
    let mut img = image::load_from_memory(&raw).ok()?;
    if img.width().max(img.height()) > 2400 { img = img.thumbnail(2400, 2400); }
    let pname = format!("{stamp}-preview.png");
    let ppath = dir.join(&pname);
    img.to_rgba8().save(&ppath).ok()?;
    Some((pname, ppath))
}

fn finalize_part(part: &Path, filename: Option<&str>, preview_b64: Option<&str>) -> Result<Value, String> {
    let len = fs::metadata(part).map(|m| m.len()).map_err(|e| format!("Could not inspect uploaded file: {e}"))?;
    if len == 0 { return Err("File is empty.".into()); }
    if len > MAX_BYTES { return Err(format!("File exceeds the {} limit.", human_size(MAX_BYTES))); }
    let dir = paths::work("attachments");
    fs::create_dir_all(&dir).map_err(|e| format!("Could not prepare attachments folder: {e}"))?;
    let stamp = format!("{}-{:02}", paths::stamp(), COUNT.fetch_add(1, Ordering::SeqCst) + 1);
    let filename = filename.map(|f| paths::base_name(f).trim().to_string()).filter(|f| !f.is_empty());
    let label = filename.clone().unwrap_or_else(|| "pasted image".to_string());
    let ext = label.rfind('.').map(|i| label[i..].to_lowercase()).unwrap_or_default();
    let is_image = filename.is_none() || IMAGE_EXT.contains(&ext.as_str());

    if is_image {
        // If the browser supplied a downscaled vision preview for a large image, keep BOTH:
        // 1) the untouched full-resolution original on disk, and
        // 2) a crisp <=2400px preview so every AI vision API can inspect it without hitting size caps.
        if let Some(prev) = preview_b64.filter(|s| !s.is_empty())
            && let Some((pname, ppath)) = save_vision_preview(&dir, &stamp, prev)
        {
            let orig_name = format!("{stamp}-{}", safe_filename(&label));
            let orig_path = dir.join(&orig_name);
            fs::rename(part, &orig_path).map_err(|e| format!("Could not save attachment: {e}"))?;
            let size_s = human_size(len);
            let note = format!("image preview of {label} ({size_s}); untouched full-resolution original is at {}", orig_path.display());
            remember(&Info { name: pname.clone(), kind: "image".into(), label: label.clone(), read: ppath.display().to_string(), note });
            remember(&Info { name: orig_name.clone(), kind: "doc".into(), label: label.clone(), read: orig_path.display().to_string(), note: format!("full-resolution original image {label} ({size_s})") });
            return Ok(json!({
                "ok": true, "name": pname, "kind": "image", "label": label,
                "url": format!("/att/{pname}"), "original_url": format!("/att/{orig_name}"),
                "original_name": orig_name, "bytes": len
            }));
        }
        // Small-to-medium images without a separate preview: keep the existing fast decode-to-PNG path.
        if len <= 24_000_000
            && let Ok(raw) = fs::read(part)
            && let Ok(mut img) = image::load_from_memory(&raw)
        {
            if img.width().max(img.height()) > 2400 { img = img.thumbnail(2400, 2400); }
            let name = format!("{stamp}.png");
            let path = dir.join(&name);
            if img.to_rgba8().save(&path).is_ok() {
                let _ = fs::remove_file(part);
                remember(&Info { name: name.clone(), kind: "image".into(), label: label.clone(), read: path.display().to_string(), note: "image".into() });
                return Ok(json!({"ok": true, "name": name, "kind": "image", "label": label, "url": format!("/att/{name}"), "bytes": len}));
            }
        }
        if filename.is_none() { return Err("Could not decode pasted image.".into()); }
        // Enormous image (>24 MB) without browser preview: keep the untouched full-res file on disk.
        let orig_name = format!("{stamp}-{}", safe_filename(&label));
        let orig_path = dir.join(&orig_name);
        fs::rename(part, &orig_path).map_err(|e| format!("Could not save attachment: {e}"))?;
        let size_s = human_size(len);
        // If <=64 MB and Rust can decode it, generate a companion vision preview so AIs can see it cleanly.
        if len <= MAX_INLINE_DECODE && let Ok(mut img) = image::open(&orig_path) {
            if img.width().max(img.height()) > 2400 { img = img.thumbnail(2400, 2400); }
            let pname = format!("{stamp}-preview.png");
            let ppath = dir.join(&pname);
            if img.to_rgba8().save(&ppath).is_ok() {
                let note = format!("image preview of {label} ({size_s}); untouched full-resolution original is at {}", orig_path.display());
                remember(&Info { name: pname.clone(), kind: "image".into(), label: label.clone(), read: ppath.display().to_string(), note });
                return Ok(json!({
                    "ok": true, "name": pname, "kind": "image", "label": label,
                    "url": format!("/att/{pname}"), "original_url": format!("/att/{orig_name}"),
                    "original_name": orig_name, "bytes": len
                }));
            }
        }
        let kind = if BROWSER_IMAGE_EXT.contains(&ext.as_str()) { "image" } else { "doc" };
        let note = format!("large image file {label} ({size_s})");
        remember(&Info { name: orig_name.clone(), kind: kind.into(), label: label.clone(), read: orig_path.display().to_string(), note });
        return Ok(json!({"ok": true, "name": orig_name, "kind": kind, "label": label, "url": format!("/att/{orig_name}"), "bytes": len}));
    }

    let name = format!("{stamp}-{}", safe_filename(&label));
    let path = dir.join(&name);
    fs::rename(part, &path).map_err(|e| format!("Could not save attachment: {e}"))?;
    let shown = path.display().to_string();
    let size_s = human_size(len);
    let mut info = Info { name: name.clone(), kind: "doc".into(), label: label.clone(), read: shown.clone(), note: format!("document ({size_s})") };
    if OFFICE_EXT.contains(&ext.as_str()) && len <= MAX_INLINE_DECODE {
        match fs::read(&path).map_err(|e| e.to_string()).and_then(|raw| extract_office_text(&raw, &ext)) {
            Ok(text) if fs::write(format!("{shown}.txt"), &text).is_ok() => {
                info.read = format!("{shown}.txt");
                info.note = format!("text extracted from {label} ({size_s}); the original file is at {shown}");
            }
            _ => info.note = format!("{label} ({size_s}) could not be converted to text; it cannot be read directly"),
        }
    } else if ext == ".pdf" {
        info.note = format!("PDF document {label} ({size_s})");
    } else {
        let mut sample = [0u8; 4096];
        let n = fs::File::open(&path).and_then(|mut f| f.read(&mut sample)).unwrap_or(0);
        let slice = &sample[..n];
        let looks_text = n > 0 && (!slice.contains(&0) || slice.starts_with(&[0xff, 0xfe]) || slice.starts_with(&[0xfe, 0xff]));
        info.note = if looks_text { format!("document {label} ({size_s})") } else { format!("binary file {label} ({size_s}): it cannot be read as text, so use tools or scripts on its path if its contents matter") };
    }
    remember(&info);
    Ok(json!({"ok": true, "name": name, "kind": "doc", "label": label, "url": format!("/att/{name}"), "bytes": len}))
}

fn save_raw(raw: Vec<u8>, filename: Option<&str>) -> Option<Value> {
    if raw.is_empty() || raw.len() as u64 > MAX_BYTES { return None; }
    let mut cur = Cursor::new(raw);
    save_stream(&mut cur, filename, None).ok()
}

static UNESCAPE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&(#x[0-9a-fA-F]+|#[0-9]+|amp|lt|gt|quot|apos);").unwrap());
static LAST_NUM_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+").unwrap());
static DOCX_PARA_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"</(?:w:p)>").unwrap());
static DOCX_TEXT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<(?:w:t)(?:\s[^>]*)?>([^<]*)").unwrap());
static ODT_PARA_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"</(?:text:p|text:h)>").unwrap());
static ODT_TEXT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<(?:text:p|text:h|text:span)(?:\s[^>]*)?>([^<]*)").unwrap());
static PPTX_PARA_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"</(?:a:p)>").unwrap());
static PPTX_TEXT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<(?:a:t)(?:\s[^>]*)?>([^<]*)").unwrap());
static RTF_PARD_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\pard?\b").unwrap());
static RTF_HEX_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\'[0-9a-f]{2}").unwrap());
static RTF_CTRL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\[a-zA-Z]+-?\d* ?").unwrap());
static SLIDE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^ppt/slides/slide\d+\.xml$").unwrap());
static XLSX_T_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<t[^>]*>([^<]*)</t>").unwrap());
static XLSX_SI_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<si>(.*?)</si>").unwrap());
static XLSX_SHEET_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^xl/worksheets/sheet\d+\.xml$").unwrap());
static XLSX_ROW_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<row[^>]*>(.*?)</row>").unwrap());
static XLSX_CELL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<c([^>]*)>(.*?)</c>").unwrap());
static XLSX_V_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<v>([^<]*)</v>").unwrap());

fn unescape(s: &str) -> String {
    UNESCAPE_RE.replace_all(s, |c: &regex::Captures| {
        let e = &c[1];
        let ch = match e {
            "amp" => Some('&'), "lt" => Some('<'), "gt" => Some('>'), "quot" => Some('"'), "apos" => Some('\''),
            _ if e.starts_with("#x") => u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32),
            _ => e[1..].parse::<u32>().ok().and_then(char::from_u32),
        };
        ch.map(String::from).unwrap_or_else(|| c[0].to_string())
    }).to_string()
}

fn xml_text_re(xml: &str, para: &Regex, text: &Regex) -> String {
    let lines: Vec<String> = para.split(xml).map(|p| text.captures_iter(p).map(|c| c[1].to_string()).collect()).collect();
    unescape(&lines.join("\n"))
}

fn last_number(s: &str) -> u32 { LAST_NUM_RE.find_iter(s).last().and_then(|m| m.as_str().parse().ok()).unwrap_or(0) }

fn extract_office_text(raw: &[u8], ext: &str) -> Result<String, String> {
    if ext == ".rtf" {
        let text: String = raw.iter().map(|&b| b as char).collect();
        let text = RTF_PARD_RE.replace_all(&text, "\n");
        let text = RTF_HEX_RE.replace_all(&text, "");
        let text = RTF_CTRL_RE.replace_all(&text, "");
        return Ok(text.replace(['{', '}'], "").trim().to_string());
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(raw)).map_err(|e| e.to_string())?;
    let names: Vec<String> = zip.file_names().filter_map(|n| n.ok().map(|c| c.to_string())).collect();
    let mut left = UNPACKED_MAX;
    let mut part = |name: &str| -> Result<String, String> {
        let mut bytes = Vec::new();
        zip.by_name(name).map_err(|e| e.to_string())?.take(left + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        left = left.checked_sub(bytes.len() as u64).ok_or(TOO_BIG_UNPACKED)?;
        Ok(String::from_utf8_lossy(&bytes).to_string())
    };
    match ext {
        ".docx" => Ok(xml_text_re(&part("word/document.xml")?, &DOCX_PARA_RE, &DOCX_TEXT_RE)),
        ".odt" => Ok(xml_text_re(&part("content.xml")?, &ODT_PARA_RE, &ODT_TEXT_RE)),
        ".pptx" => {
            let mut slides: Vec<&String> = names.iter().filter(|n| SLIDE_RE.is_match(n)).collect();
            slides.sort_by_key(|n| last_number(n));
            let mut parts = Vec::new();
            for (k, n) in slides.iter().enumerate() {
                parts.push(format!("--- Slide {} ---\n{}", k + 1, xml_text_re(&part(n)?, &PPTX_PARA_RE, &PPTX_TEXT_RE)));
            }
            Ok(parts.join("\n\n"))
        }
        ".xlsx" => {
            let shared: Vec<String> = if names.iter().any(|n| n == "xl/sharedStrings.xml") {
                XLSX_SI_RE.captures_iter(&part("xl/sharedStrings.xml")?)
                    .map(|si| unescape(&XLSX_T_RE.captures_iter(&si[1]).map(|c| c[1].to_string()).collect::<String>()))
                    .collect()
            } else { Vec::new() };
            let mut sheets: Vec<&String> = names.iter().filter(|n| XLSX_SHEET_RE.is_match(n)).collect();
            sheets.sort();
            let (mut parts, mut out_left) = (Vec::new(), UNPACKED_MAX);
            for (k, n) in sheets.iter().enumerate() {
                let xml = part(n)?;
                let mut rows = Vec::new();
                for row in XLSX_ROW_RE.captures_iter(&xml).take(2000) {
                    let mut cells = Vec::new();
                    for c in XLSX_CELL_RE.captures_iter(&row[1]) {
                        let (attrs, inner) = (&c[1], &c[2]);
                        let mut val = XLSX_V_RE.captures(inner).or_else(|| XLSX_T_RE.captures(inner)).map(|m| m[1].to_string()).unwrap_or_default();
                        if attrs.contains("t=\"s\"") && let Some(s) = val.parse::<usize>().ok().and_then(|i| shared.get(i)) {
                            val = s.clone();
                        }
                        let val = unescape(&val);
                        out_left = out_left.checked_sub(val.len() as u64 + 1).ok_or(TOO_BIG_UNPACKED)?;
                        cells.push(val);
                    }
                    rows.push(cells.join("\t"));
                }
                parts.push(format!("--- Sheet {} ---\n{}", k + 1, rows.join("\n")));
            }
            Ok(parts.join("\n\n"))
        }
        _ => Ok(String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// A .docx whose one part unpacks to `size` bytes of the same letter.
    fn docx(size: usize) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let deflate = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        z.start_file("word/document.xml", deflate).unwrap();
        z.write_all(b"<w:p><w:t>").unwrap();
        let chunk = vec![b'a'; 1 << 20];
        let mut left = size;
        while left > 0 {
            let n = left.min(chunk.len());
            z.write_all(&chunk[..n]).unwrap();
            left -= n;
        }
        z.write_all(b"</w:t></w:p>").unwrap();
        z.finish().unwrap().into_inner()
    }

    #[test]
    fn a_sheet_that_repeats_one_long_string_is_not_read_past_the_limit() {
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let deflate = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        z.start_file("xl/sharedStrings.xml", deflate).unwrap();
        // one shared string of 1 MB, named by 2000 rows of 120 cells: 240 GB if every copy were made
        z.write_all(format!("<sst><si><t>{}</t></si></sst>", "b".repeat(1 << 20)).as_bytes()).unwrap();
        z.start_file("xl/worksheets/sheet1.xml", deflate).unwrap();
        let row = format!("<row>{}</row>", "<c t=\"s\"><v>0</v></c>".repeat(120));
        z.write_all(format!("<worksheet><sheetData>{}</sheetData></worksheet>", row.repeat(2000)).as_bytes()).unwrap();
        let xlsx = z.finish().unwrap().into_inner();
        assert!(xlsx.len() < 1_000_000, "small packed");
        assert_eq!(extract_office_text(&xlsx, ".xlsx").unwrap_err(), TOO_BIG_UNPACKED);
    }

    #[test]
    fn an_office_file_that_unpacks_to_too_much_is_not_read() {
        assert_eq!(extract_office_text(&docx(10), ".docx").unwrap().trim(), "aaaaaaaaaa");
        let bomb = docx(UNPACKED_MAX as usize + 1);
        assert!(bomb.len() < 1_000_000, "small packed");
        assert_eq!(extract_office_text(&bomb, ".docx").unwrap_err(), TOO_BIG_UNPACKED);
    }

    #[test]
    fn an_attachment_is_only_ever_a_file_in_the_attachments_folder() {
        for bad in ["../config.json", "a/b.txt", "..", ".", "/etc/hosts", "", "x\\y.txt"] {
            assert!(info(bad).is_none(), "{bad}");
        }
    }

    /// A small real picture in a folder of its own (with a space in its name), for `pictures_in`.
    fn a_picture(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("fridae-pics {}", paths::random_hex(4)));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        image::RgbaImage::from_pixel(3, 2, image::Rgba([200, 40, 40, 255])).save(&path).unwrap();
        path
    }

    #[test]
    fn remote_outputs_are_workspace_snapshots() {
        let pic = a_picture("shot.png");
        let pdf = pic.with_file_name("my report.pdf");
        fs::write(&pdf, b"%PDF-test").unwrap();
        let mix = pic.with_file_name("mix.wav");
        fs::write(&mix, b"RIFF\0audio").unwrap();
        let output = pictures_in("[mix](attachment:mix.wav)", pic.parent());
        let id = output["attachment:mix.wav"].as_str().unwrap().strip_prefix("/att/").unwrap();
        assert_eq!(fs::read(paths::work("attachments").join(id)).unwrap(), b"RIFF\0audio");
        assert!(pictures_in("[mix](attachment:mix.wav)", None).is_empty());
        let got = pictures_in("![shot](shot.png) [report](my%20report.pdf) [bad](attachment:../bad.bin)", pic.parent());
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(got["shot.png"].as_str().unwrap().starts_with("/img/"));
        let id = got["my%20report.pdf"].as_str().unwrap().strip_prefix("/att/").unwrap();
        assert_eq!(fs::read(paths::work("attachments").join(id)).unwrap(), b"%PDF-test");
    }

    #[test]
    fn pictures_an_ai_shows_are_copied_where_the_page_can_show_them() {
        let pic = a_picture("shot.png");
        let p = pic.display().to_string().replace('\\', "/");
        let spaced = format!("<{p}>");
        let as_file = format!("file://{}{}", if p.starts_with('/') { "" } else { "/" }, p.replace(' ', "%20"));
        let text = format!("Here it is:\n\n![The menu]({spaced})\n\nAgain: ![again]({as_file}) and ![same]({spaced}).");
        let got = pictures_in(&text, pic.parent());
        assert_eq!(got.len(), 2, "{got:?}");
        for key in [p.as_str(), as_file.as_str()] {
            let url = got[key].as_str().unwrap();
            let name = url.strip_prefix("/img/").unwrap();
            let kept = image::open(paths::work("chat-images").join(name)).unwrap();
            assert_eq!((kept.width(), kept.height()), (3, 2));
        }
        // Outside workspace (None) and outside PATHS.work must be rejected
        assert!(pictures_in(&text, None).is_empty());
    }

    #[test]
    fn only_pictures_on_this_computer_are_shown() {
        let pic = a_picture("notes.png");
        let p = pic.display().to_string().replace('\\', "/");
        let not_a_picture = pic.with_extension("txt");
        fs::write(&not_a_picture, b"hi").unwrap();
        let fake = pic.with_file_name("fake.png");
        fs::write(&fake, b"not a png").unwrap();
        let text = format!(
            "[a link, not a picture](<{p}>) ![web](https://example.com/a.png) ![share](//host/share/a.png) \
             ![remote](file://host/share/a.png) ![text](<{}>) ![missing](<{}>) ![broken](<{}>) ![relative](shots/a.png)",
            not_a_picture.display(),
            pic.with_file_name("gone.png").display(),
            fake.display()
        );
        assert!(pictures_in(&text, pic.parent()).is_empty(), "{:?}", pictures_in(&text, pic.parent()));
        assert!(pictures_in("no pictures here", pic.parent()).is_empty());
    }

    #[test]
    fn a_picture_path_is_read_as_a_link_writes_it() {
        assert_eq!(percent_decoded("/a/My%20Shots/x%2Fy.png%"), "/a/My Shots/x/y.png%");
        assert_eq!(percent_decoded("%zz%4"), "%zz%4");
        #[cfg(unix)]
        {
            assert_eq!(local_picture("file:///Users/a/My%20Shots/x.PNG#L3").as_deref(), Some("/Users/a/My Shots/x.PNG"));
            assert_eq!(local_picture("file://localhost/tmp/x.jpg").as_deref(), Some("/tmp/x.jpg"));
            assert_eq!(local_picture("/tmp/x.svg"), None);
        }
    }

    #[test]
    fn chunked_upload_streams_multi_chunk_binary_and_preserves_bytes() {
        let part1 = vec![0xABu8; 300_000];
        let part2 = vec![0xCDu8; 200_000];
        let started = begin_upload(Some("big_stem.wav"), Some((part1.len() + part2.len()) as u64)).unwrap();
        let id = started["id"].as_str().unwrap().to_string();
        let r1 = write_upload_chunk(&id, 0, &mut Cursor::new(&part1)).unwrap();
        assert_eq!(r1["written"].as_u64(), Some(300_000));
        // Wrong offset must be rejected without corrupting session
        assert!(write_upload_chunk(&id, 0, &mut Cursor::new(&part2)).is_err());
        let r2 = write_upload_chunk(&id, 300_000, &mut Cursor::new(&part2)).unwrap();
        assert_eq!(r2["written"].as_u64(), Some(500_000));
        let done = finish_upload(&id, None).unwrap();
        assert_eq!(done["ok"], true);
        assert_eq!(done["kind"], "doc");
        assert_eq!(done["bytes"].as_u64(), Some(500_000));
        let name = done["name"].as_str().unwrap();
        let saved = fs::read(paths::work("attachments").join(name)).unwrap();
        assert_eq!(saved.len(), 500_000);
        assert!(saved[..300_000].iter().all(|&b| b == 0xAB));
        assert!(saved[300_000..].iter().all(|&b| b == 0xCD));
        let meta = info(name).unwrap();
        assert!(meta.note.contains("488 KB") || meta.note.contains("big_stem.wav"), "{}", meta.note);
    }

    #[test]
    fn chunked_upload_with_vision_preview_keeps_full_original_and_preview() {
        let mut png_bytes = Vec::new();
        image::RgbaImage::from_pixel(4, 4, image::Rgba([20, 120, 240, 255]))
            .write_to(&mut Cursor::new(&mut png_bytes), image::ImageFormat::Png)
            .unwrap();
        let prev_b64 = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(&png_bytes));
        // Pretend full-res original is raw bytes uploaded in chunks
        let fake_master = vec![0x89u8; 4096];
        let started = begin_upload(Some("8k_poster.png"), Some(fake_master.len() as u64)).unwrap();
        let id = started["id"].as_str().unwrap().to_string();
        write_upload_chunk(&id, 0, &mut Cursor::new(&fake_master)).unwrap();
        let done = finish_upload(&id, Some(&prev_b64)).unwrap();
        assert_eq!(done["kind"], "image");
        let pname = done["name"].as_str().unwrap();
        let orig_name = done["original_name"].as_str().unwrap();
        assert_eq!(fs::read(paths::work("attachments").join(orig_name)).unwrap(), fake_master);
        let meta = info(pname).unwrap();
        assert_eq!(meta.kind, "image");
        assert!(meta.note.contains(orig_name), "{}", meta.note);
    }

    #[test]
    fn abort_upload_cleans_up_part_file() {
        let started = begin_upload(Some("cancelled.mov"), Some(1024)).unwrap();
        let id = started["id"].as_str().unwrap().to_string();
        let part = paths::work("attachments").join(format!(".up-{id}.part"));
        assert!(part.is_file());
        abort_upload(&id);
        assert!(!part.exists());
    }
}
