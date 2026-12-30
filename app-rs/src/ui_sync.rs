//! Instant LAN UI sync across Windows, macOS, and Linux.
//!
//! Because `ui/` (`index.html`, `app.js`, `app.css`, `graph3d.js`, `themes.js`, `chunks/*.js`) is
//! platform-independent, a paired always-on server (`dockert1`) serves its active UI manifest and
//! files over paired TLS (`/api/ui-sync/manifest`, `/api/ui-sync/file`). Desktop copies pull only
//! changed files into `private_dir()/ui-live` (outside AI-writable folders and without breaking
//! macOS `.app` code signing), verify every file's SHA-256 and size, and swap atomically.
//! Upgrading the native binary automatically invalidates `ui-live` via `kit_hash`.

use sha2::{Digest, Sha256};

use crate::prelude::*;
use crate::paths::VERSION;

const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;
const MAX_FILES: usize = 512;
const TOP_FILES: [&str; 6] = ["index.html", "app.js", "app.css", "graph3d.js", "themes.js", "logo.png"];
const REQUIRED_FILES: [&str; 3] = ["index.html", "app.js", "app.css"];
const CFG_KEY: &str = "ui_sync";

static BUSY: AtomicBool = AtomicBool::new(false);
static STATE: Mutex<Option<Value>> = Mutex::new(None);
static MANIFEST_CACHE: LazyLock<Mutex<Option<(PathBuf, u64, Value)>>> = LazyLock::new(|| Mutex::new(None));

/// Where synced UI files live on disk (inside `private_dir()`, never writable by AI tools).
pub fn live_dir() -> PathBuf {
    paths::private_dir().join("ui-live")
}

/// Bundled read-only UI folder shipped inside the installed app/kit.
pub fn bundled_dir() -> PathBuf {
    PATHS.kit.join("ui")
}

pub fn enabled() -> bool {
    paths::load_config_arc().get(CFG_KEY).and_then(Value::as_bool).unwrap_or(true)
}

pub fn set_enabled(on: bool) {
    paths::update_config(|cfg| cfg.insert(CFG_KEY.into(), json!(on)));
    with_state(|s| s["enabled"] = json!(on));
    if !on {
        clear_live();
    }
}

/// Strictly allowlisted UI relative paths: fixed top-level assets plus `chunks/<safe>.js` and `fonts/<safe>`.
pub fn safe_ui_rel(rel: &str) -> bool {
    if rel.is_empty() || rel.len() > 160 || rel.contains('\\') || rel.contains('\0') || rel.starts_with('/') {
        return false;
    }
    if TOP_FILES.contains(&rel) {
        return true;
    }
    let valid_seg = |s: &str| {
        !s.is_empty()
            && !s.starts_with('.')
            && !s.contains("..")
            && s.is_plain(".-_")
    };
    if let Some(seg) = rel.strip_prefix("chunks/") {
        return seg.ends_with(".js") && valid_seg(seg);
    }
    if let Some(seg) = rel.strip_prefix("fonts/") {
        return valid_seg(seg);
    }
    false
}

fn sha256_file(path: &Path) -> Option<(String, u64)> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.file_type().is_file() || meta.len() > MAX_FILE_BYTES { return None; }
    Some((paths::sha256_file(path).ok()?, meta.len()))
}

fn mtime_secs(path: &Path) -> u64 { fs::metadata(path).map_or(0, |m| paths::changed(&m).as_secs()) }

#[allow(dead_code)]
fn file_quick_sig(path: &Path) -> (u128, u64) {
    let Ok(m) = fs::symlink_metadata(path) else { return (0, 0) };
    (paths::changed(&m).as_nanos(), m.len())
}

/// Fast metadata-only fingerprint over all allowlisted UI files (zero file reads, zero SHA-256).
#[allow(dead_code)]
fn dir_quick_sig(dir: &Path) -> u64 {
    use std::hash::Hasher;
    let mut h = crate::store_util::Fx::default();
    for name in TOP_FILES {
        let (mt, len) = file_quick_sig(&dir.join(name));
        h.write(name.as_bytes());
        h.write_u128(mt);
        h.write_u64(len);
    }
    for sub in ["chunks", "fonts"] {
        let mut count = 0u64;
        let (mut xor_h, mut sum_h) = (0u64, 0u64);
        if let Ok(entries) = fs::read_dir(dir.join(sub)) {
            for e in entries.flatten() {
                let (mt, len) = file_quick_sig(&e.path());
                let mut eh = crate::store_util::Fx::default();
                eh.write(e.file_name().as_encoded_bytes());
                eh.write_u128(mt);
                eh.write_u64(len);
                let v = eh.finish();
                xor_h ^= v;
                sum_h = sum_h.wrapping_add(v);
                count += 1;
            }
        }
        h.write_u64(count);
        h.write_u64(xor_h);
        h.write_u64(sum_h);
    }
    h.finish()
}

fn dir_stamp(dir: &Path) -> u64 {
    let mut stamp = 0u64;
    for name in ["index.html", "app.js", "app.css", "manifest.json", "synced.json"] {
        stamp = stamp.rotate_left(7) ^ mtime_secs(&dir.join(name));
    }
    stamp
}

/// Compute a deterministic SHA-256 manifest for all allowlisted UI files in `dir`.
pub fn build_manifest(dir: &Path) -> Value {
    let mut files: BTreeMap<String, (String, u64)> = BTreeMap::new();
    let mut max_mtime = 0u64;
    let mut add = |rel: String, full: PathBuf| {
        if files.len() >= MAX_FILES || !safe_ui_rel(&rel) {
            return;
        }
        if let Some((sha, size)) = sha256_file(&full) {
            max_mtime = max_mtime.max(mtime_secs(&full));
            files.insert(rel, (sha, size));
        }
    };
    for name in TOP_FILES {
        let full = dir.join(name);
        if full.is_file() {
            add(name.to_string(), full);
        }
    }
    for sub in ["chunks", "fonts"] {
        let sub_dir = dir.join(sub);
        if let Ok(entries) = fs::read_dir(&sub_dir) {
            for e in entries.flatten() {
                if let Some(name) = e.file_name().to_str() {
                    let rel = format!("{sub}/{name}");
                    add(rel, e.path());
                }
            }
        }
    }

    let mut combined = Sha256::new();
    let mut files_json = Map::new();
    for (rel, (sha, size)) in &files {
        combined.update(rel.as_bytes());
        combined.update(b":");
        combined.update(sha.as_bytes());
        combined.update(b"\n");
        files_json.insert(rel.clone(), json!({"sha256": sha, "size": size}));
    }
    let hash = paths::hex(&combined.finalize());

    // Tracked manifests omit built_at. Use file times for LAN downgrade protection,
    // preserving explicit timestamps from older builds and synced copies when hashes match.
    let disk_manifest = read_json(dir.join("manifest.json"))
        .filter(|v| v.str("hash") == Some(hash.as_str()));
    let built_at = disk_manifest.as_ref().and_then(|v| v["built_at"].as_u64()).unwrap_or(max_mtime);
    let version = disk_manifest
        .as_ref()
        .and_then(|v| v.str("version"))
        .nonblank()
        .unwrap_or(VERSION);

    json!({
        "ok": true,
        "version": version,
        "built_at": built_at,
        "hash": hash,
        "files": files_json,
    })
}

/// What `dir` holds by its own `manifest.json` (written when the page was built) while every file still has the size it
/// says; else worked out from the files. For telling a later change: no need to read every byte at each start.
#[cfg(not(feature = "window"))]
fn stated_manifest(dir: &Path) -> Value {
    let said: Value = crate::store_util::read_json_or_default(&dir.join("manifest.json"));
    let same = |(rel, file): (&String, &Value)| fs::metadata(dir.join(rel)).is_ok_and(|m| Some(m.len()) == file["size"].as_u64());
    if said["files"].as_object().is_some_and(|files| !files.is_empty() && files.iter().all(same)) { said } else { build_manifest(dir) }
}

fn cached_manifest(dir: &Path) -> Value {
    let stamp = dir_stamp(dir);
    let mut cache = lock(&MANIFEST_CACHE);
    if let Some((ref cached_dir, cached_stamp, ref val)) = *cache
        && cached_dir == dir
        && cached_stamp == stamp
    {
        return val.clone();
    }
    let val = build_manifest(dir);
    *cache = Some((dir.to_path_buf(), stamp, val.clone()));
    val
}

fn bundled_hash_and_time(bundled: &Path) -> (String, u64) {
    let m = cached_manifest(bundled);
    (m.text("hash").to_string(), m.uint("built_at"))
}

fn live_valid(live: &Path, bundled: &Path) -> Option<Value> {
    if !REQUIRED_FILES.iter().all(|f| live.join(f).is_file()) {
        return None;
    }
    let synced: Value = parse_json(&fs::read_to_string(live.join("synced.json")).ok()?)?;
    let (kit_hash, _) = bundled_hash_and_time(bundled);
    if kit_hash.is_empty() || synced.str("kit_hash") != Some(kit_hash.as_str()) {
        return None;
    }
    Some(synced)
}

/// Resolve a UI static file (`"index.html"`, `"app.js"`, `"chunks/foo.js"`, etc.), preferring
/// verified `private_dir()/ui-live` when active and falling back to bundled `PATHS.kit/ui`.
pub fn resolve_file(rel: &str) -> PathBuf {
    resolve_file_in(&live_dir(), &bundled_dir(), enabled(), rel)
}

fn resolve_file_in(live: &Path, bundled: &Path, is_enabled: bool, rel: &str) -> PathBuf {
    if is_enabled && safe_ui_rel(rel) && live_valid(live, bundled).is_some() {
        let candidate = live.join(rel);
        if candidate.is_file() {
            return candidate;
        }
        // a page that was open before the last sync, and has not loaded itself again yet, still asks for its own chunks
        let before = live.with_file_name("ui-live.prev").join(rel);
        if rel.starts_with("chunks/") && !bundled.join(rel).is_file() && before.is_file() {
            return before;
        }
    }
    bundled.join(rel)
}

/// Active UI directory served to clients and advertised in `GET /api/ui-sync/manifest`.
pub fn active_dir() -> PathBuf {
    let live = live_dir();
    let bundled = bundled_dir();
    if enabled() && live_valid(&live, &bundled).is_some() {
        live
    } else {
        bundled
    }
}

/// `GET /api/ui-sync/manifest`: manifest of the UI this machine is currently serving.
pub fn manifest_api() -> Value {
    cached_manifest(&active_dir())
}

/// `GET /api/ui-sync/file?path=<rel>`: verified path to one UI file, or `None` if disallowed/missing.
pub fn file_for_api(rel: &str) -> Option<PathBuf> {
    if !safe_ui_rel(rel) {
        return None;
    }
    let p = resolve_file(rel);
    p.is_file().then_some(p)
}

pub fn clear_live() {
    let _ = fs::remove_dir_all(live_dir());
    let _ = fs::remove_dir_all(paths::private_dir().join("ui-live.staging"));
    let _ = fs::remove_dir_all(paths::private_dir().join("ui-live.prev"));
    with_state(|s| {
        s["active"] = json!(false);
        s["hash"] = json!("");
        s["source"] = json!("");
        s["synced_at"] = json!(0);
        s["status"] = json!("idle");
        s["error"] = json!("");
    });
}

fn with_state<T>(f: impl FnOnce(&mut Value) -> T) -> T {
    let mut g = lock(&STATE);
    let st = g.get_or_insert_with(|| {
        let live = live_dir();
        let bundled = bundled_dir();
        let synced = if enabled() { live_valid(&live, &bundled) } else { None };
        json!({
            "enabled": enabled(),
            "active": synced.is_some(),
            "status": if synced.is_some() { "synced" } else { "idle" },
            "hash": synced.as_ref().and_then(|v| v.str("hash")).unwrap_or(""),
            "source": synced.as_ref().and_then(|v| v.str("source")).unwrap_or(""),
            "synced_at": synced.as_ref().and_then(|v| v["synced_at"].as_u64()).unwrap_or(0),
            "built_at": synced.as_ref().and_then(|v| v["built_at"].as_u64()).unwrap_or(0),
            "downloaded": 0,
            "error": "",
        })
    });
    f(st)
}

pub fn state() -> Value {
    with_state(|s| s.clone())
}

#[derive(Debug, PartialEq, Eq)]
pub enum SyncOutcome {
    UpToDate,
    SkippedOlder,
    Synced { hash: String, downloaded: usize, reused: usize, css_only: bool },
}

/// Core verified UI sync: validates `remote` manifest, reuses unchanged files from `live`/`bundled`,
/// downloads only changed files via `fetch_file`, checks every SHA-256 & size, and swaps atomically.
pub fn apply_manifest<F>(
    live: &Path,
    bundled: &Path,
    source_name: &str,
    remote: &Value,
    mut fetch_file: F,
) -> Result<SyncOutcome>
where
    F: FnMut(&str) -> Result<Vec<u8>>,
{
    if remote["ok"].as_bool() != Some(true) {
        bail!("Remote UI manifest was not ok.");
    }
    let remote_hash = remote.text("hash").trim();
    if remote_hash.len() != 64 || !remote_hash.is_hex() {
        bail!("Remote UI manifest hash is invalid.");
    }
    let remote_built = remote.uint("built_at");
    let Some(files_map) = remote["files"].as_object() else {
        bail!("Remote UI manifest has no files.");
    };
    if files_map.is_empty() || files_map.len() > MAX_FILES {
        bail!("Remote UI manifest file count out of bounds.");
    }
    for req in REQUIRED_FILES {
        if !files_map.contains_key(req) {
            bail!("Remote UI manifest is missing {req}.");
        }
    }

    let (kit_hash, kit_built) = bundled_hash_and_time(bundled);
    let current_live = live_valid(live, bundled);
    let active_hash = current_live
        .as_ref()
        .and_then(|v| v.str("hash"))
        .unwrap_or(kit_hash.as_str());
    let active_built = current_live
        .as_ref()
        .and_then(|v| v["built_at"].as_u64())
        .unwrap_or(kit_built);

    if remote_hash.eq_ignore_ascii_case(active_hash) {
        return Ok(SyncOutcome::UpToDate);
    }
    // Never downgrade a newer local build with an older remote build when timestamps are known.
    if remote_built > 0 && active_built > 0 && remote_built < active_built {
        return Ok(SyncOutcome::SkippedOlder);
    }

    // Validate all entries before creating staging dir.
    let mut entries: Vec<(String, String, u64)> = Vec::with_capacity(files_map.len());
    let mut total_bytes = 0u64;
    for (rel, info) in files_map {
        if !safe_ui_rel(rel) {
            bail!("Disallowed UI path: {rel}");
        }
        let sha = info.text("sha256");
        let size = info.uint("size");
        if sha.len() != 64
            || !sha.is_hex()
            || (size == 0 && REQUIRED_FILES.contains(&rel.as_str()))
            || size > MAX_FILE_BYTES
        {
            bail!("Invalid checksum or size for {rel}.");
        }
        total_bytes = total_bytes.saturating_add(size);
        if total_bytes > MAX_TOTAL_BYTES {
            bail!("Remote UI bundle exceeds size limit.");
        }
        entries.push((rel.clone(), sha.to_string(), size));
    }

    let parent = live.parent().ok_or("Invalid ui-live path.")?;
    fs::create_dir_all(parent).str_err()?;
    let staging = parent.join("ui-live.staging");
    let prev = parent.join("ui-live.prev");
    let _ = fs::remove_dir_all(&staging);
    rc::ensure_private_dir(&staging).str_err()?;

    let mut downloaded = 0usize;
    let mut reused = 0usize;
    let mut downloaded_rels: Vec<String> = Vec::new();
    let copy_local = |rel: &str, want_sha: &str, want_size: u64, dst: &Path| -> bool {
        for base in [live, bundled] {
            let src = base.join(rel);
            if let Some((got_sha, got_size)) = sha256_file(&src)
                && got_size == want_size
                && got_sha.eq_ignore_ascii_case(want_sha)
            {
                if let Some(p) = dst.parent() {
                    let _ = fs::create_dir_all(p);
                }
                if fs::copy(&src, dst).is_ok() {
                    return true;
                }
            }
        }
        false
    };

    let build_res: Result = (|| {
        for (rel, want_sha, want_size) in &entries {
            let dst = staging.join(rel);
            if copy_local(rel, want_sha, *want_size, &dst) {
                reused += 1;
                continue;
            }
            let raw = fetch_file(rel)?;
            if raw.len() as u64 != *want_size {
                bail!("Size mismatch for {rel}.");
            }
            let got_sha = paths::sha256(&raw);
            if !got_sha.eq_ignore_ascii_case(want_sha) {
                bail!("Checksum mismatch for {rel}.");
            }
            if let Some(p) = dst.parent() {
                fs::create_dir_all(p).str_err()?;
            }
            fs::write(&dst, &raw).str_err()?;
            downloaded += 1;
            downloaded_rels.push(rel.clone());
        }
        // Verify overall manifest hash matches what the server declared.
        let built = build_manifest(&staging);
        if built.text("hash") != remote_hash {
            bail!("Staged UI bundle hash mismatch.");
        }
        let synced_at = rc::unix_now();
        let manifest_out = json!({
            "version": remote.str("version").unwrap_or(VERSION),
            "built_at": remote_built,
            "hash": remote_hash,
            "files": remote["files"],
        });
        fs::write(staging.join("manifest.json"), manifest_out.to_string()).str_err()?;
        let synced_meta = json!({
            "kit_hash": kit_hash,
            "hash": remote_hash,
            "built_at": remote_built,
            "source": source_name,
            "synced_at": synced_at,
        });
        fs::write(staging.join("synced.json"), synced_meta.to_string()).str_err()?;
        Ok(())
    })();

    if let Err(e) = build_res {
        let _ = fs::remove_dir_all(&staging);
        return Err(e);
    }

    // Atomic swap: live -> prev, staging -> live. The one before stays, for the pages still open on it (`resolve_file_in`).
    let _ = fs::remove_dir_all(&prev);
    let had_live = live.exists();
    if had_live && let Err(e) = fs::rename(live, &prev) {
        let _ = fs::remove_dir_all(&staging);
        bail!("Could not swap existing ui-live: {e}");
    }
    if let Err(e) = fs::rename(&staging, live) {
        if had_live {
            let _ = fs::rename(&prev, live);
        }
        let _ = fs::remove_dir_all(&staging);
        bail!("Could not activate staged ui-live: {e}");
    }
    // Invalidate manifest cache so active_dir() reflects the new live bundle immediately.
    if let Ok(mut c) = MANIFEST_CACHE.lock() {
        *c = None;
    }

    let css_only = !downloaded_rels.is_empty() && downloaded_rels.iter().all(|r| r == "app.css");
    Ok(SyncOutcome::Synced { hash: remote_hash.to_string(), downloaded, reused, css_only })
}

/// Pull latest UI from the paired always-on server (`primary_server_peer`) once.
pub fn sync_now() -> Value {
    if !enabled() {
        return state();
    }
    if BUSY.replace(true) {
        return state();
    }
    let _lowers = paths::Lowers(&BUSY);
    with_state(|s| {
        s["status"] = json!("syncing");
        s["error"] = json!("");
    });

    let Some(peer) = crate::memory::sync::primary_server_peer() else {
        with_state(|s| {
            if s["active"].as_bool() == Some(true) {
                s["status"] = json!("synced");
            } else {
                s["status"] = json!("idle");
            }
        });
        return state();
    };

    let fetch_json = |path: &str| -> Result<Value> {
        let a = crate::remote_client::forward_within(
            crate::remote_client::book(),
            &peer.id,
            "GET",
            path,
            &[],
            b"",
            secs(15),
        );
        if a.status != 200 {
            bail!("{} answered HTTP {} for {path}.", peer.name, a.status);
        }
        let mut raw = Vec::new();
        a.body.take(4 * 1024 * 1024).read_to_end(&mut raw).str_err()?;
        serde_json::from_slice(&raw).str_err()
    };

    let outcome = (|| -> Result<SyncOutcome> {
        let manifest = fetch_json("/api/ui-sync/manifest")?;
        apply_manifest(&live_dir(), &bundled_dir(), &peer.name, &manifest, |rel| {
            let url = format!("/api/ui-sync/file?path={rel}");
            let a = crate::remote_client::forward_within(
                crate::remote_client::book(),
                &peer.id,
                "GET",
                &url,
                &[],
                b"",
                secs(30),
            );
            if a.status != 200 {
                bail!("Could not fetch {rel} (HTTP {}).", a.status);
            }
            let mut raw = Vec::new();
            a.body.take(MAX_FILE_BYTES + 1).read_to_end(&mut raw).str_err()?;
            Ok(raw)
        })
    })();

    let now_s = rc::unix_now();
    match outcome {
        Ok(SyncOutcome::Synced { hash, downloaded, css_only, .. }) => {
            with_state(|s| {
                s["active"] = json!(true);
                s["status"] = json!("synced");
                s["hash"] = json!(&hash);
                s["source"] = json!(&peer.name);
                s["synced_at"] = json!(now_s);
                s["downloaded"] = json!(downloaded);
                s["error"] = json!("");
            });
            agents::BUS.put("ui_updated", json!({"hash": hash, "source": peer.name, "css_only": css_only}));
        }
        Ok(SyncOutcome::UpToDate | SyncOutcome::SkippedOlder) => with_state(|s| {
            let active = live_valid(&live_dir(), &bundled_dir()).is_some();
            s["active"] = json!(active);
            s["status"] = json!(if active { "synced" } else { "current" });
            s["source"] = json!(peer.name);
            s["error"] = json!("");
        }),
        Err(e) => with_state(|s| {
            s["status"] = json!("error");
            s["error"] = json!(clamp_chars(&e, 200));
        }),
    }
    state()
}

/// True iff two manifests differ ONLY in `app.css` (same `index.html`, `app.js`, chunks, etc.).
#[allow(dead_code)]
pub fn diff_is_css_only(prev: &Value, next: &Value) -> bool {
    let (Some(a), Some(b)) = (prev["files"].as_object(), next["files"].as_object()) else {
        return false;
    };
    if a.len() != b.len() {
        return false;
    }
    let mut css_changed = false;
    for (k, v) in b {
        let same = a.get(k).and_then(|x| x.str("sha256")) == v.str("sha256");
        if !same {
            if k == "app.css" {
                css_changed = true;
            } else {
                return false;
            }
        }
    }
    css_changed
}

/// Background live UI watcher:
/// - Desktop builds: pull newer UI over LAN from the paired server every 5s and emit `ui_updated`.
/// - Headless server: watch its own `ui/` folder every 5s and emit `ui_updated` so open web tabs live-reload.
pub fn watch() {
    #[cfg(feature = "window")]
    {
        sleep(secs(3));
        loop {
            if enabled() {
                let _ = sync_now();
            }
            sleep(secs(5));
        }
    }
    #[cfg(not(feature = "window"))]
    {
        let mut dir = active_dir();
        let mut prev_sig = dir_quick_sig(&dir);
        let mut prev = stated_manifest(&dir);
        let notify = crate::store_util::DirNotify::new().filter(|n| watch_folders(n, &dir));
        let mut watched = folder_id(&dir);
        let mut unsettled = 0;
        while !agents::shutting() {
            let changed = match &notify {
                _ if unsettled > 0 => {
                    sleep(secs(1));
                    true
                }
                Some(n) => n.wait(secs(5)),
                None => {
                    sleep(secs(5));
                    true
                }
            };
            if agents::shutting() {
                break;
            }
            // an update puts another folder in this one's place: what watched the old one says nothing about the new
            let id = folder_id(&dir);
            if !changed && id == watched {
                continue;
            }
            watched = id;
            dir = active_dir();
            if let Some(n) = &notify {
                watch_folders(n, &dir);
            }
            let sig = dir_quick_sig(&dir);
            if sig == prev_sig {
                unsettled = 0;
                continue;
            }
            // in the middle of being put there: no page may load itself again onto half of one. A folder changed by hand,
            // whose manifest.json never says what is in it, is taken as it is after a few seconds.
            let next = build_manifest(&dir);
            if !whole(&dir, &next) && unsettled < 5 {
                unsettled += 1;
                continue;
            }
            unsettled = 0;
            if !REQUIRED_FILES.iter().all(|f| dir.join(f).is_file()) {
                continue;
            }
            prev_sig = sig;
            let next_h = next.text("hash");
            if !next_h.is_empty() && next_h != prev.text("hash") {
                let css_only = diff_is_css_only(&prev, &next);
                if let Ok(mut c) = MANIFEST_CACHE.lock() {
                    *c = None;
                }
                agents::BUS.put("ui_updated", json!({"hash": next_h, "source": "local", "css_only": css_only}));
                prev = next;
            }
        }
    }
}

#[cfg(not(feature = "window"))]
fn watch_folders(n: &crate::store_util::DirNotify, dir: &Path) -> bool {
    let ok = n.add_dir(dir);
    for sub in ["chunks", "fonts"] {
        let _ = n.add_dir(&dir.join(sub));
    }
    ok
}

/// Which folder is there now, whatever its name: another one has the place after an update. None when there is none.
#[cfg(not(feature = "window"))]
fn folder_id(dir: &Path) -> Option<u64> {
    #[cfg(unix)]
    return fs::metadata(dir).ok().map(|m| std::os::unix::fs::MetadataExt::ino(&m));
    #[cfg(not(unix))]
    fs::metadata(dir).ok().map(|_| 0)
}

/// Whether `found` (what is in `dir`) is what its own manifest.json says a page has.
#[cfg(not(feature = "window"))]
fn whole(dir: &Path, found: &Value) -> bool {
    let said: Value = crate::store_util::read_json_or_default(&dir.join("manifest.json"));
    said.str("hash").is_some_and(|h| h == found.text("hash"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_ui(dir: &Path, app_js: &[u8], chunk: &[u8], built_at: u64) -> Value {
        fs::create_dir_all(dir.join("chunks")).unwrap();
        fs::write(dir.join("index.html"), b"<!doctype html><html></html>").unwrap();
        fs::write(dir.join("app.js"), app_js).unwrap();
        fs::write(dir.join("app.css"), b"body{color:#fff}").unwrap();
        fs::write(dir.join("chunks").join("chunk-AAA.js"), chunk).unwrap();
        let mut m = build_manifest(dir);
        m["built_at"] = json!(built_at);
        fs::write(dir.join("manifest.json"), m.to_string()).unwrap();
        m
    }

    #[test]
    fn unstamped_manifest_uses_file_times_for_lan_downgrade_checks() {
        let kit = paths::test_dir("ui-sync-unstamped");
        let mut manifest = make_ui(&kit, b"current", b"chunk", 1000);
        manifest.as_object_mut().unwrap().remove("built_at");
        fs::write(kit.join("manifest.json"), manifest.to_string()).unwrap();

        let (hash, built) = bundled_hash_and_time(&kit);
        assert_eq!(hash, manifest.text("hash"));
        assert!(built > 1 && built >= mtime_secs(&kit.join("app.js")));
        let older = make_ui(&kit.join("remote"), b"older", b"chunk", built - 1);
        let result = apply_manifest(&kit.join("live"), &kit, "server", &older, |_| panic!("should not fetch"));
        assert_eq!(result.unwrap(), SyncOutcome::SkippedOlder);
        fs::remove_dir_all(kit).unwrap();
    }

    #[test]
    fn safe_ui_rel_enforces_strict_allowlist() {
        assert!(safe_ui_rel("index.html"));
        assert!(safe_ui_rel("app.js"));
        assert!(safe_ui_rel("chunks/chunk-ABC123.js"));
        assert!(safe_ui_rel("fonts/Inter-Regular.woff2"));
        assert!(!safe_ui_rel("../secrets.json"));
        assert!(!safe_ui_rel("chunks/../app.js"));
        assert!(!safe_ui_rel("chunks/evil.html"));
        assert!(!safe_ui_rel("/etc/passwd"));
        assert!(!safe_ui_rel("config.json"));
    }

    #[test]
    fn an_open_page_still_gets_its_own_chunks_after_a_sync() {
        let root = paths::test_dir("ui-sync-open-page");
        let _ = fs::remove_dir_all(&root);
        let (bundled, remote_dir, live) = (root.join("kit-ui"), root.join("remote-ui"), root.join("priv").join("ui-live"));
        make_ui(&bundled, b"0", b"0", 1000);
        fs::rename(bundled.join("chunks/chunk-AAA.js"), bundled.join("chunks/chunk-KIT.js")).unwrap();
        let mut kit = build_manifest(&bundled);
        kit["built_at"] = json!(1000);
        fs::write(bundled.join("manifest.json"), kit.to_string()).unwrap();
        let sync = |app: &[u8], chunk: &str, built: u64| {
            let _ = fs::remove_dir_all(remote_dir.join("chunks"));
            make_ui(&remote_dir, app, chunk.as_bytes(), built);
            fs::rename(remote_dir.join("chunks/chunk-AAA.js"), remote_dir.join("chunks").join(chunk)).unwrap();
            let mut m = build_manifest(&remote_dir);
            m["built_at"] = json!(built);
            let out = apply_manifest(&live, &bundled, "server", &m, |rel| fs::read(remote_dir.join(rel)).map_err(|e| e.to_string())).unwrap();
            assert!(matches!(out, SyncOutcome::Synced { .. }), "{out:?}");
        };
        sync(b"1", "chunk-ONE.js", 2000);
        sync(b"2", "chunk-TWO.js", 3000);
        let read = |rel: &str| fs::read_to_string(resolve_file_in(&live, &bundled, true, rel)).unwrap_or_default();
        assert_eq!(read("chunks/chunk-TWO.js"), "chunk-TWO.js");
        assert_eq!(read("chunks/chunk-ONE.js"), "chunk-ONE.js", "the page from before");
        assert_eq!(read("chunks/chunk-KIT.js"), "0", "one opened on the app's own files");
        assert_eq!(read("app.js"), "2", "never an old file under a name that stays");
        sync(b"3", "chunk-THREE.js", 4000);
        assert_eq!(read("chunks/chunk-ONE.js"), "", "two versions back is gone");
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(not(feature = "window"))]
    #[test]
    fn a_page_put_there_by_halves_is_told_from_a_whole_one() {
        let root = paths::test_dir("ui-sync-halves");
        let _ = fs::remove_dir_all(&root);
        let (ui, other) = (root.join("ui"), root.join("other"));
        make_ui(&ui, b"1", b"1", 1);
        assert!(whole(&ui, &build_manifest(&ui)));
        fs::write(ui.join("app.js"), b"2").unwrap();
        assert!(!whole(&ui, &build_manifest(&ui)));
        assert!(!whole(&root.join("nothing"), &build_manifest(&root.join("nothing"))));
        let was = folder_id(&ui);
        make_ui(&other, b"2", b"2", 2);
        assert!(was.is_some() && folder_id(&root.join("nothing")).is_none());
        fs::rename(&ui, root.join("away")).unwrap();
        fs::rename(&other, &ui).unwrap();
        #[cfg(unix)]
        assert_ne!(was, folder_id(&ui), "another folder in its place");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn sync_reuses_unchanged_files_verifies_sha256_and_invalidates_on_kit_upgrade() {
        let root = paths::test_dir("ui-sync-e2e");
        let _ = fs::remove_dir_all(&root);
        let bundled = root.join("kit-ui");
        let remote_dir = root.join("remote-ui");
        let live = root.join("priv").join("ui-live");

        make_ui(&bundled, b"console.log('v1');", b"export const x=1;", 1000);
        let remote = make_ui(&remote_dir, b"console.log('v2-newer');", b"export const x=1;", 2000);

        let mut fetched = Vec::new();
        let out = apply_manifest(&live, &bundled, "dockert1", &remote, |rel| {
            fetched.push(rel.to_string());
            fs::read(remote_dir.join(rel)).map_err(|e| e.to_string())
        })
        .unwrap();
        assert_eq!(out, SyncOutcome::Synced { hash: remote["hash"].as_str().unwrap().into(), downloaded: 1, reused: 3, css_only: false });
        assert_eq!(fetched, vec!["app.js"]);

        // CSS-only change reports css_only == true (live stylesheet hot-swap without page reload).
        fs::write(remote_dir.join("app.css"), b"body{color:#0f0}").unwrap();
        let mut css_remote = build_manifest(&remote_dir);
        css_remote["built_at"] = json!(2500);
        let out_css = apply_manifest(&live, &bundled, "dockert1", &css_remote, |rel| fs::read(remote_dir.join(rel)).map_err(|e| e.to_string())).unwrap();
        assert_eq!(out_css, SyncOutcome::Synced { hash: css_remote["hash"].as_str().unwrap().into(), downloaded: 1, reused: 3, css_only: true });
        assert!(diff_is_css_only(&remote, &css_remote));
        assert!(!diff_is_css_only(&build_manifest(&bundled), &remote));
        assert_eq!(resolve_file_in(&live, &bundled, true, "app.js"), live.join("app.js"));
        // Disabled sync falls back to bundled immediately.
        assert_eq!(resolve_file_in(&live, &bundled, false, "app.js"), bundled.join("app.js"));

        // Re-syncing identical manifest is a no-op; an older manifest is skipped.
        assert_eq!(apply_manifest(&live, &bundled, "dockert1", &css_remote, |_| panic!("should not fetch")).unwrap(), SyncOutcome::UpToDate);
        assert_eq!(apply_manifest(&live, &bundled, "dockert1", &remote, |_| panic!("should not fetch")).unwrap(), SyncOutcome::SkippedOlder);

        // Empty 0-byte esbuild chunks (e.g. CSS-only split modules) sync cleanly too.
        fs::write(remote_dir.join("chunks").join("chunk-EMPTY.js"), b"").unwrap();
        let mut empty_chunk_remote = build_manifest(&remote_dir);
        empty_chunk_remote["built_at"] = json!(2800);
        let out_empty = apply_manifest(&live, &bundled, "dockert1", &empty_chunk_remote, |rel| fs::read(remote_dir.join(rel)).map_err(|e| e.to_string())).unwrap();
        assert_eq!(out_empty, SyncOutcome::Synced { hash: empty_chunk_remote["hash"].as_str().unwrap().into(), downloaded: 1, reused: 4, css_only: false });
        assert_eq!(fs::read(live.join("chunks").join("chunk-EMPTY.js")).unwrap(), b"");

        // Tampered file fails SHA-256 verification and keeps previous valid live dir intact!
        let bad_remote = make_ui(&remote_dir, b"console.log('v3');", b"export const x=1;", 3000);
        let err = apply_manifest(&live, &bundled, "dockert1", &bad_remote, |_| Ok(b"CORRUPTED".to_vec())).unwrap_err();
        assert!(err.contains("Size mismatch") || err.contains("Checksum mismatch"), "{err}");
        assert_eq!(fs::read(live.join("app.js")).unwrap(), b"console.log('v2-newer');");

        // Native binary upgrade changes bundled kit hash -> ui-live auto-invalidates to bundled!
        make_ui(&bundled, b"console.log('native-v4');", b"export const x=1;", 4000);
        if let Ok(mut c) = MANIFEST_CACHE.lock() {
            *c = None;
        }
        assert_eq!(resolve_file_in(&live, &bundled, true, "app.js"), bundled.join("app.js"));
    }
}
