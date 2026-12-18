//! Auto-update for the installed app.
//!
//! Releases live on GitHub (paths::UPDATE_REPO). The app asks GitHub for the latest release and picks the file made
//! for its own system (`pick_asset`): Windows `Fridae.zip` (the release's only .zip: older Windows copies take the
//! first .zip they see), macOS `Fridae-macOS.dmg`, Linux `Fridae-linux-<arch>.AppImage` or `.tar.gz`. When it is newer
//! it is downloaded and checked against the checksum and size GitHub reports (a release without a checksum is never
//! installed). It waits in the app's private folder (`stage`), which no AI's file tools may write
//! (`paths::app_protected`), and only a program inside that folder is ever started from it.
//! When `UPDATE_PUBKEY` (a free 64-hex Ed25519 public key) is configured at build time, the updater also fetches
//! `<asset>.sig` and verifies the detached RFC 8032 Ed25519 signature over `fridae-release-v1\n{version}\n{name}\n{size}\n{sha256}\n`
//! before unpacking or staging anything (fail-closed if missing or invalid).
//!
//! Installing: Windows and the Linux folder (.tar.gz) unpack it beside the work folder and the new program copies itself
//! over the install folder after the app has closed (splash.rs). A Linux AppImage is downloaded beside itself and
//! renamed over itself (one atomic step), then started again. A Mac cannot swap its own .app from a disk image, so it
//! says a version is out and opens the release page.

use crate::paths::Start;
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::paths::{self, EXE_NAME, FORMER_REPO, OLD_EXE_NAME, PATHS, UPDATE_PUBKEY, UPDATE_REPO, VERSION};

/// The program in an unpacked update: `Fridae.exe`, `Fridae`, `Fridae.app/Contents/MacOS/Fridae`, or pre-rename names.
fn program_in(folder: &std::path::Path) -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        let app_exe = folder.join("Fridae.app").join("Contents").join("MacOS").join(EXE_NAME);
        if app_exe.is_file() {
            return Some(app_exe);
        }
        let direct_bundle = folder.join("Contents").join("MacOS").join(EXE_NAME);
        if direct_bundle.is_file() {
            return Some(direct_bundle);
        }
    }
    [EXE_NAME, OLD_EXE_NAME].iter().map(|n| folder.join(n)).find(|p| p.is_file())
}

/// Where a downloaded update waits: in the app's private folder, outside every folder an AI is given.
pub(crate) fn stage() -> PathBuf {
    paths::private_dir().join("update")
}

/// Optional LAN dev-release drop folder on a server (`private_dir()/dev-releases/`): paired machines on the
/// `dev` update channel pull matching archives directly over LAN before falling back to GitHub `tags/dev`.
pub(crate) fn dev_releases_dir() -> PathBuf {
    paths::private_dir().join("dev-releases")
}

/// Marker recording the SHA-256 of the last dev build installed, so rolling `dev` releases with the same semver
/// (`3.0.0`) still auto-update once without ever looping.
pub(crate) fn installed_marker() -> PathBuf {
    paths::private_dir().join("update-installed.json")
}

/// On macOS, the `.app` bundle holding this running executable (e.g. `/Applications/Fridae.app`), if any.
pub fn mac_app_bundle() -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let exe = paths::current_exe()?;
    let macos = exe.parent()?;
    if macos.file_name().and_then(|n| n.to_str()) != Some("MacOS") {
        return None;
    }
    let contents = macos.parent()?;
    if contents.file_name().and_then(|n| n.to_str()) != Some("Contents") {
        return None;
    }
    let app = contents.parent()?;
    app.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("app")).then(|| app.to_path_buf())
}

/// Where an update waited before: in the data folder, which the AIs' tools can reach. Never read, only removed.
fn old_stage() -> PathBuf {
    PATHS.home.join("update")
}

/// The system's own tar (never one found on PATH, which an AI's folder could come first on).
const TAR: [&str; 2] = ["/usr/bin/tar", "/bin/tar"];

fn write_ready(payload: Value) -> Result<(), String> {
    fs::write(stage().join("ready.json"), payload.to_string()).map_err(|e| e.to_string())
}

/// What `ready.json` in `stage` says is waiting, only when it is inside `stage`: an unpacked folder under
/// `stage/files` holding the program (itself inside that folder too), or an AppImage beside the running one
/// (`running`). Anything else in the file is never used.
fn ready_in(stage: &Path, running: Option<&Path>) -> Option<Value> {
    let info: Value = serde_json::from_str(&fs::read_to_string(stage.join("ready.json")).ok()?).ok()?;
    let ok = match (info["folder"].as_str(), info["appimage"].as_str()) {
        (Some(folder), _) => program_inside(stage, Path::new(folder)).is_some(),
        (None, Some(new)) => running.is_some_and(|r| Path::new(new) == appimage_beside(r)) && Path::new(new).is_file(),
        _ => false,
    };
    ok.then_some(info)
}

/// The program in `folder`, when both are really inside `stage/files` (links followed).
fn program_inside(stage: &Path, folder: &Path) -> Option<PathBuf> {
    let files = stage.join("files").canonicalize().ok()?;
    let folder = folder.canonicalize().ok()?;
    let program = program_in(&folder)?.canonicalize().ok()?;
    (folder.starts_with(&files) && program.starts_with(&folder)).then_some(program)
}

const NO_CHECKSUM: &str = "This release has no checksum to check the download against, so it was not installed.";
const BAD_SIGNATURE: &str = "This release's signature could not be verified, so it was not installed.";

/// Canonical signed payload matching `packaging/sign_release.py`.
fn signature_payload(version: &str, name: &str, size: u64, sha256: &str) -> String {
    format!("fridae-release-v1\n{version}\n{name}\n{size}\n{}\n", sha256.to_ascii_lowercase())
}

/// Verifies a detached Ed25519 release signature when `pubkey_hex` is configured (fail-closed).
/// When `pubkey_hex` is empty, returns `Ok(())` so unsigned releases still work via SHA-256 + size.
fn verify_release_signature(
    pubkey_hex: &str,
    version: &str,
    name: &str,
    size: u64,
    sha256: &str,
    sig_hex: Option<&str>,
) -> Result<(), &'static str> {
    let pk_trim = pubkey_hex.trim();
    if pk_trim.is_empty() {
        return Ok(());
    }
    let pk = crate::ed25519_verify::decode_hex::<32>(pk_trim).ok_or(BAD_SIGNATURE)?;
    let sig = sig_hex.and_then(crate::ed25519_verify::decode_hex::<64>).ok_or(BAD_SIGNATURE)?;
    let payload = signature_payload(version, name, size, sha256);
    if crate::ed25519_verify::verify(&pk, payload.as_bytes(), &sig) {
        Ok(())
    } else {
        Err(BAD_SIGNATURE)
    }
}

/// The largest download an update may be: far more than any release of the app (a few hundred megabytes), and
/// never a size that would fill the disk or overflow a count.
const MOST_DOWNLOAD: u64 = 4 << 30;

/// Whether a release says what its file must be: a SHA-256 and a size (no more than `MOST_DOWNLOAD`). One that does
/// not is never downloaded.
fn has_checksum(sha: &str, size: u64) -> bool {
    sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()) && size > 0 && size <= MOST_DOWNLOAD
}

/// Whether a download is the file the release named: as many bytes as it said, and its SHA-256.
fn download_ok(want_sha: &str, want_size: u64, got_sha: &str, got_size: u64) -> Result<(), &'static str> {
    if !has_checksum(want_sha, want_size) {
        return Err(NO_CHECKSUM);
    }
    if got_size != want_size || !got_sha.eq_ignore_ascii_case(want_sha) {
        return Err("The download did not match its checksum, so it was thrown away.");
    }
    Ok(())
}

fn parse(v: &str) -> Vec<u64> {
    let mut out: Vec<u64> = v
        .trim_start_matches(['v', 'V'])
        .split('.')
        .map(|p| p.chars().filter(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0))
        .collect();
    while out.len() < 3 {
        out.push(0);
    }
    out
}

pub fn newer(a: &str, b: &str) -> bool {
    parse(a) > parse(b)
}

/// Which build of the app this is, which decides the release file it takes and whether it can install it itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Build {
    Windows,
    Mac,
    /// started from an AppImage (`$APPIMAGE` names it)
    LinuxAppImage,
    /// the plain Linux folder from the .tar.gz
    LinuxTar,
}

/// The AppImage this copy runs from (its runtime sets `$APPIMAGE`).
fn appimage() -> Option<PathBuf> {
    std::env::var_os("APPIMAGE").filter(|v| !v.is_empty()).map(PathBuf::from).filter(|p| p.is_file())
}

pub fn this_build() -> Build {
    if cfg!(windows) {
        Build::Windows
    } else if cfg!(target_os = "macos") {
        Build::Mac
    } else if appimage().is_some() {
        Build::LinuxAppImage
    } else {
        Build::LinuxTar
    }
}

/// Whether a build can install its own updates (Windows .zip, Linux .tar.gz/.AppImage, and macOS .tar.gz inside a `.app` bundle).
fn installs_itself(build: Build) -> bool {
    match build {
        Build::Mac => !cfg!(target_os = "macos") || mac_app_bundle().is_some(),
        Build::Windows | Build::LinuxAppImage | Build::LinuxTar => true,
    }
}

/// Whether this release asset can be unpacked and self-installed on `build` (macOS `.dmg` opens the releases page instead).
fn can_install_asset(build: Build, asset_name: &str) -> bool {
    installs_itself(build) && archive_of(asset_name).is_some()
}

/// The names one processor goes by in file names.
fn arch_names(arch: &str) -> &'static [&'static str] {
    match arch {
        "x86_64" => &["x86_64", "amd64", "x64"],
        "aarch64" => &["aarch64", "arm64"],
        _ => &[],
    }
}

/// The release file for a build on a processor (`std::env::consts::ARCH`). Windows takes `Fridae.zip`, or else the
/// first .zip that names no other system; a Mac prefers a `.tar.gz` (for self-install on reopen), else a `.dmg`, or a
/// file naming macOS; Linux takes an .AppImage (when running from one) or a .tar.gz naming Linux and its arch.
pub fn pick_asset<'a>(assets: &'a [Value], build: Build, arch: &str) -> Option<&'a Value> {
    let name = |a: &Value| a["name"].as_str().unwrap_or("").to_lowercase();
    let names_other_system = |n: &str| ["mac", "darwin", "linux", "appimage"].iter().any(|w| n.contains(w));
    let all_arches = ["x86_64", "amd64", "x64", "aarch64", "arm64"];
    let fits_arch = |n: &str| arch_names(arch).iter().any(|a| n.contains(a)) || !all_arches.iter().any(|a| n.contains(a));
    match build {
        Build::Windows => assets.iter().find(|a| name(a) == "fridae.zip").or_else(|| assets.iter().find(|a| name(a).ends_with(".zip") && !names_other_system(&name(a)))),
        // Apple silicon takes arch-less or arm64/universal macOS assets; Intel Macs require x86_64/intel/universal.
        Build::Mac => {
            let is_mac = |n: &str| ["macos", "darwin"].iter().any(|w| n.contains(w));
            let for_this_mac = |n: &str| n.contains("universal") || if arch == "aarch64" { fits_arch(n) } else { arch_names(arch).iter().any(|a| n.contains(a)) || (arch == "x86_64" && n.contains("intel")) };
            assets
                .iter()
                .find(|a| (name(a).ends_with(".tar.gz") || name(a).ends_with(".tgz")) && is_mac(&name(a)) && for_this_mac(&name(a)))
                .or_else(|| assets.iter().find(|a| name(a).ends_with(".dmg") && for_this_mac(&name(a))))
                .or_else(|| assets.iter().find(|a| is_mac(&name(a)) && for_this_mac(&name(a))))
        }
        Build::LinuxAppImage => assets.iter().find(|a| name(a).ends_with(".appimage") && fits_arch(&name(a))),
        // never the server build (`...-headless.tar.gz`, no window): the app's own is the other .tar.gz
        Build::LinuxTar => assets.iter().find(|a| name(a).ends_with(".tar.gz") && name(a).contains("linux") && !name(a).contains("headless") && fits_arch(&name(a))),
    }
}

fn http(seconds: u64) -> ureq::Agent {
    use std::{collections::HashMap, sync::{LazyLock, Mutex}};
    use ureq::tls::{TlsConfig, TlsProvider};
    static AGENTS: LazyLock<Mutex<HashMap<u64, ureq::Agent>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
    let mut map = AGENTS.lock().unwrap_or_else(|e| e.into_inner());
    map.entry(seconds)
        .or_insert_with(|| {
            ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(seconds)))
                .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).build())
                .build()
                .into()
        })
        .clone()
}

struct Release {
    version: String,
    url: String,
    /// Optional paired LAN peer id when fetched from a local server's `/api/dev-releases/`.
    lan_peer: Option<String>,
    /// the asset's file name, which says how it is unpacked
    name: String,
    size: u64,
    sha256: String,
    /// Optional detached `<name>.sig` URL (from the same trusted release host or LAN peer) for Ed25519 verification.
    sig_url: Option<String>,
    notes: String,
    /// the release's page on GitHub, for a copy that cannot install it itself
    page: String,
    /// true for rolling `dev` builds compared by asset SHA-256 rather than semver alone
    is_dev: bool,
}

/// Safe filename inside `private_dir()/dev-releases/` (never path traversal).
fn safe_release_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    !name.is_empty()
        && name.len() <= 128
        && !name.starts_with('.')
        && !name.contains("..")
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        && (lower.ends_with(".zip") || lower.ends_with(".tar.gz") || lower.ends_with(".tgz") || lower.ends_with(".appimage") || lower.ends_with(".dmg"))
}

/// SHA-256 of each dev-release archive, keyed by path and file identity (size, mtime, and on Unix inode + ctime).
/// Every paired machine on the `dev` channel asks for the manifest once a minute, and the archives run to
/// gigabytes, so each file is hashed once per change rather than once per request. A stale entry could only make a
/// client's own checksum check fail; it can never vouch for different bytes, because any write moves ctime.
static DEV_DIGESTS: Mutex<Option<std::collections::HashMap<PathBuf, (String, String)>>> = Mutex::new(None);
#[cfg(test)]
static DEV_HASHED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn file_stamp(meta: &fs::Metadata) -> String {
    let mtime = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        format!("{}:{mtime}:{}:{}:{}", meta.len(), meta.ino(), meta.ctime(), meta.ctime_nsec())
    }
    #[cfg(not(unix))]
    format!("{}:{mtime}", meta.len())
}

fn dev_release_digest(p: &Path, meta: &fs::Metadata) -> Option<String> {
    let stamp = file_stamp(meta);
    if let Some((s, hex)) = DEV_DIGESTS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(p))
        && *s == stamp
    {
        return Some(hex.clone());
    }
    let mut f = fs::File::open(p).ok()?;
    let mut sha = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => sha.update(&buf[..n]),
            Err(_) => return None,
        }
    }
    #[cfg(test)]
    DEV_HASHED.fetch_add(1, Ordering::SeqCst);
    let hex = paths::hex(&sha.finalize());
    // Only remember a digest for a file that did not change while it was read.
    if fs::symlink_metadata(p).is_ok_and(|after| file_stamp(&after) == stamp) {
        DEV_DIGESTS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).insert(p.to_path_buf(), (stamp, hex.clone()));
    }
    Some(hex)
}

/// `GET /api/dev-releases/manifest`: lists verified artifacts placed in `private_dir()/dev-releases/` for paired LAN peers.
pub fn dev_releases_manifest() -> Value {
    let dir = dev_releases_dir();
    let mut assets = Vec::new();
    for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
        let p = entry.path();
        let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
        if !safe_release_name(&name) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&p) else { continue };
        if !meta.file_type().is_file() || meta.len() == 0 || meta.len() > MOST_DOWNLOAD {
            continue;
        }
        let Some(hex) = dev_release_digest(&p, &meta) else { continue };
        assets.push(json!({
            "name": name,
            "size": meta.len(),
            "digest": format!("sha256:{hex}"),
        }));
    }
    // forget archives that are gone, so the cache never outgrows the folder
    let listed: Vec<PathBuf> = assets.iter().filter_map(|a| a["name"].as_str().map(|n| dir.join(n))).collect();
    if let Some(m) = DEV_DIGESTS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        m.retain(|k, _| !k.starts_with(&dir) || listed.contains(k));
    }
    assets.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    json!({"ok": true, "tag_name": "dev", "version": VERSION, "assets": assets})
}

/// `GET /api/dev-releases/file?name=<name>`: verified path inside `private_dir()/dev-releases/`.
pub fn dev_release_file(name: &str) -> Option<PathBuf> {
    if !safe_release_name(name) {
        return None;
    }
    let p = dev_releases_dir().join(name);
    let meta = fs::symlink_metadata(&p).ok()?;
    (meta.file_type().is_file() && meta.len() > 0 && meta.len() <= MOST_DOWNLOAD).then_some(p)
}

pub fn channel() -> String {
    match paths::load_config_arc().get("update_channel").and_then(Value::as_str) {
        Some("dev") => "dev".into(),
        _ => "stable".into(),
    }
}

pub fn set_channel(ch: &str) {
    let norm = if ch.eq_ignore_ascii_case("dev") { "dev" } else { "stable" };
    let prev = channel();
    paths::update_config(|cfg| cfg.insert("update_channel".into(), json!(norm)));
    set("channel", json!(norm));
    if prev != norm {
        if let Ok(mut last) = LAST_GH_DEV_CHECK.lock() {
            *last = None;
        }
        clear_stage();
        set("status", json!("idle"));
        set("latest", Value::Null);
        set("error", json!(""));
    }
}

fn installed_dev_sha() -> String {
    fs::read_to_string(installed_marker())
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v["sha256"].as_str().map(str::to_string))
        .unwrap_or_default()
}

fn staged_sha() -> Option<String> {
    let info = ready_in(&stage(), appimage().as_deref())?;
    info["sha256"].as_str().filter(|s| s.len() == 64).map(str::to_string)
}

/// Whether the staged update should be applied on startup (newer semver on `stable`, or new asset SHA-256 on `dev`).
pub fn should_apply_on_startup() -> bool {
    let Some(info) = ready_in(&stage(), appimage().as_deref()) else { return false };
    let ver = info["version"].as_str().unwrap_or("");
    if info["channel"].as_str() == Some("dev") {
        let sha = info["sha256"].as_str().unwrap_or("");
        return !sha.is_empty() && !sha.eq_ignore_ascii_case(&installed_dev_sha());
    }
    newer(ver, VERSION)
}

/// Check paired LAN server's `/api/dev-releases/manifest` first when on the `dev` channel.
fn check_lan_dev() -> Option<Found> {
    let peer = crate::memory::sync::primary_server_peer()?;
    let a = crate::remote_client::forward_within(
        crate::remote_client::book(),
        &peer.id,
        "GET",
        "/api/dev-releases/manifest",
        &[],
        b"",
        Duration::from_secs(10),
    );
    if a.status != 200 {
        return None;
    }
    let mut raw = Vec::new();
    a.body.take(1024 * 1024).read_to_end(&mut raw).ok()?;
    let rel: Value = serde_json::from_slice(&raw).ok()?;
    if rel["ok"].as_bool() != Some(true) {
        return None;
    }
    let assets = rel["assets"].as_array()?;
    let asset = pick_asset(assets, this_build(), std::env::consts::ARCH)?;
    let name = asset["name"].as_str()?.to_string();
    if !safe_release_name(&name) {
        return None;
    }
    let sha256 = asset["digest"].as_str().unwrap_or("").strip_prefix("sha256:").unwrap_or("").to_string();
    let size = asset["size"].as_u64().unwrap_or(0);
    if !has_checksum(&sha256, size) {
        return None;
    }
    Some(Found::Release(Release {
        version: format!("dev-{}", &sha256[..8]),
        url: format!("/api/dev-releases/file?name={name}"),
        lan_peer: Some(peer.id),
        name,
        size,
        sha256,
        sig_url: None,
        notes: format!("Dev build synced over LAN from {}.", peer.name),
        page: String::new(),
        is_dev: true,
    }))
}

/// What the latest release holds for this copy.
enum Found {
    /// no release, or none that can be read
    Nothing,
    /// a release with this system's file
    Release(Release),
    /// a release without a file for this system (a Mac or Linux copy never takes the Windows zip): named, not offered
    NotForThisSystem { version: String, page: String },
}

/// The status of a newer release with no file for this system: the window says so, and the app keeps checking.
pub const UNAVAILABLE: &str = "unavailable";

/// Latest published release (or rolling `dev` release from paired LAN server / GitHub `tags/dev`).
/// Returns `Ok(None)` when a background `dev` poll skips GitHub due to cooldown (preserving existing state).
fn check(force_github: bool) -> Result<Option<Found>, String> {
    let is_dev = channel() == "dev";
    if is_dev && let Some(found) = check_lan_dev() {
        return Ok(Some(found));
    }
    if UPDATE_REPO.is_empty() {
        return Ok(Some(Found::Nothing));
    }
    if is_dev {
        let mut last = LAST_GH_DEV_CHECK.lock().unwrap_or_else(|e| e.into_inner());
        if !force_github && last.is_some_and(|t| t.elapsed() < Duration::from_secs(5 * 60)) {
            return Ok(None);
        }
        *last = Some(std::time::Instant::now());
    }
    let endpoint = if is_dev {
        format!("https://api.github.com/repos/{UPDATE_REPO}/releases/tags/dev")
    } else {
        format!("https://api.github.com/repos/{UPDATE_REPO}/releases/latest")
    };
    let mut resp = http(20)
        .get(endpoint)
        .header("User-Agent", "fridae-studios-updater")
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| e.to_string())?;
    let rel: Value = serde_json::from_str(&resp.body_mut().read_to_string().map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let pages = repo_pages();
    let mut found = release_of(&rel, this_build(), std::env::consts::ARCH, &pages.iter().map(String::as_str).collect::<Vec<_>>());
    if is_dev && let Found::Release(ref mut r) = found {
        r.is_dev = true;
        if r.sha256.len() >= 8 {
            r.version = format!("dev-{}", &r.sha256[..8]);
        }
    }
    Ok(Some(found))
}

/// The project's own addresses on GitHub: under the release repository's name, and under its name before the rename
/// (GitHub forwards that one, and a copy from before the rename only knows it).
fn repo_pages() -> Vec<String> {
    [UPDATE_REPO, FORMER_REPO].iter().filter(|r| !r.is_empty()).map(|r| format!("https://github.com/{r}/")).collect()
}

/// A page or file of the project's own releases: under one of `ours` (each ends in "/", so a longer name that only
/// starts like ours is not)
fn is_ours(url: &str, ours: &[&str]) -> bool {
    ours.iter().any(|o| o.ends_with('/') && url.starts_with(o))
}

/// What a release (GitHub's latest-release answer) holds for a build on a processor. Only files and pages of the
/// project's own releases (`ours`) count.
fn release_of(rel: &Value, build: Build, arch: &str, ours: &[&str]) -> Found {
    let Some(tag) = rel["tag_name"].as_str() else {
        return Found::Nothing;
    };
    let version = tag.trim_start_matches(['v', 'V']).to_string();
    let page = rel["html_url"].as_str().filter(|p| is_ours(p, ours)).unwrap_or("").to_string();
    let assets = rel["assets"].as_array().cloned().unwrap_or_default();
    let Some(asset) = pick_asset(&assets, build, arch) else {
        return Found::NotForThisSystem { version, page };
    };
    let url = asset["browser_download_url"].as_str().unwrap_or("").to_string();
    if !is_ours(&url, ours) {
        return Found::Nothing; // only ever download from the project's own releases
    }
    let digest = asset["digest"].as_str().unwrap_or("");
    let name = asset["name"].as_str().unwrap_or("").to_string();
    let sig_name = format!("{name}.sig");
    let sig_url = assets
        .iter()
        .find(|a| a["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(&sig_name)))
        .and_then(|a| a["browser_download_url"].as_str())
        .filter(|u| is_ours(u, ours))
        .map(str::to_string);
    Found::Release(Release {
        version,
        url,
        lan_peer: None,
        name,
        size: asset["size"].as_u64().unwrap_or(0),
        sha256: digest.strip_prefix("sha256:").unwrap_or("").to_string(),
        sig_url,
        notes: rel["body"].as_str().unwrap_or("").trim().chars().take(1200).collect(),
        page,
        is_dev: false,
    })
}

/// The version that is downloaded and waiting to be installed, if any.
pub fn staged_version() -> Option<String> {
    let info = ready_in(&stage(), appimage().as_deref())?;
    Some(info["version"].as_str().unwrap_or("").to_string()).filter(|v| !v.is_empty())
}

pub fn clear_stage() {
    let _ = fs::remove_dir_all(old_stage());
    // a downloaded AppImage waits beside the one it replaces (`appimage_beside`), outside the stage folder
    if let Some(new) = fs::read_to_string(stage().join("ready.json")).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()).and_then(|v| v["appimage"].as_str().map(PathBuf::from)) {
        if appimage().is_some_and(|a| new == appimage_beside(&a)) {
            let _ = fs::remove_file(new);
        }
    }
    let _ = fs::remove_dir_all(stage());
}

/// Where a new AppImage is downloaded: beside the running one (the same folder, so the rename over it is one step),
/// hidden: `/apps/.Fridae.AppImage.new` for `/apps/Fridae.AppImage`.
fn appimage_beside(running: &Path) -> PathBuf {
    let name = running.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Fridae.AppImage".into());
    running.with_file_name(format!(".{name}.new"))
}

/// How a release file is unpacked.
#[derive(Debug, PartialEq)]
enum Archive {
    Zip,
    TarGz,
    AppImage,
}

fn archive_of(name: &str) -> Option<Archive> {
    let n = name.to_lowercase();
    if n.ends_with(".zip") {
        Some(Archive::Zip)
    } else if n.ends_with(".tar.gz") || n.ends_with(".tgz") {
        Some(Archive::TarGz)
    } else if n.ends_with(".appimage") {
        Some(Archive::AppImage)
    } else {
        None
    }
}

/// Download and unpack a release next to the work folder.
fn download(info: &Release, progress: impl Fn(f64)) -> Result<(), String> {
    let fail = |msg: &str| {
        clear_stage();
        Err(msg.to_string())
    };
    clear_stage();
    fs::create_dir_all(stage()).map_err(|e| e.to_string())?;
    // only this user may look in it
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(stage(), fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    }
    let Some(kind) = archive_of(&info.name) else { return fail("This release has no file this computer can install.") };
    if !has_checksum(&info.sha256, info.size) {
        return fail(NO_CHECKSUM);
    }
    let running_appimage = appimage();
    let zpath = match (&kind, &running_appimage) {
        (Archive::AppImage, Some(running)) => appimage_beside(running),
        (Archive::AppImage, None) => return fail("This copy was not started from an AppImage."),
        (Archive::TarGz, _) => stage().join("update.tar.gz"),
        (Archive::Zip, _) => stage().join("update.zip"),
    };
    let total = info.size;
    let mut lan_body: Option<Box<dyn Read + Send>> = None;
    let mut http_resp: Option<ureq::http::Response<ureq::Body>> = None;
    if let Some(ref peer_id) = info.lan_peer {
        let a = crate::remote_client::forward_within(
            crate::remote_client::book(),
            peer_id,
            "GET",
            &info.url,
            &[],
            b"",
            Duration::from_secs(600),
        );
        if a.status != 200 {
            return fail(&format!("Paired server returned HTTP {} for the update.", a.status));
        }
        lan_body = Some(a.body);
    } else {
        http_resp = Some(http(900).get(&info.url).header("User-Agent", "fridae-studios-updater").call().map_err(|e| e.to_string())?);
    }
    let mut file = fs::File::create(&zpath).map_err(|e| match kind {
        Archive::AppImage => format!("Fridae can't write beside its AppImage ({e}). Move the AppImage to a folder you own, or download the new version from the releases page."),
        _ => e.to_string(),
    })?;
    let mut sha = Sha256::new();
    let mut buf = vec![0u8; 1 << 18];
    let mut done = 0u64;
    let mut copy_from = |src: &mut dyn Read| -> Result<(), String> {
        let mut reader = src.take(total.saturating_add(1));
        loop {
            let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            sha.update(&buf[..n]);
            done += n as u64;
            if total > 0 {
                progress(done as f64 / total as f64);
            }
        }
        Ok(())
    };
    if let Some(mut body) = lan_body {
        copy_from(&mut *body)?;
    } else if let Some(mut resp) = http_resp {
        copy_from(&mut resp.body_mut().as_reader())?;
    }
    drop(file);
    if let Err(e) = download_ok(&info.sha256, info.size, &paths::hex(&sha.finalize()), done) {
        if kind == Archive::AppImage {
            let _ = fs::remove_file(&zpath);
        }
        return fail(e);
    }
    if !UPDATE_PUBKEY.trim().is_empty() && info.lan_peer.is_none() {
        let sig_text = info.sig_url.as_deref().and_then(|u| {
            let mut resp = http(20).get(u).header("User-Agent", "fridae-studios-updater").call().ok()?;
            let mut raw = Vec::new();
            resp.body_mut().as_reader().take(1024).read_to_end(&mut raw).ok()?;
            String::from_utf8(raw).ok()
        });
        if let Err(e) = verify_release_signature(UPDATE_PUBKEY, &info.version, &info.name, info.size, &info.sha256, sig_text.as_deref()) {
            if kind == Archive::AppImage {
                let _ = fs::remove_file(&zpath);
            }
            return fail(e);
        }
    }
    let out = stage().join("files");
    let ch = if info.is_dev { "dev" } else { "stable" };
    match kind {
        Archive::AppImage => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&zpath, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
            }
            return write_ready(json!({"version": info.version, "sha256": info.sha256, "channel": ch, "appimage": zpath.display().to_string()}));
        }
        Archive::TarGz => {
            fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            // the system's tar (every Linux and macOS has it); drops leading "/" and refuses members with ".."
            let Some(tar) = TAR.iter().find(|p| Path::new(p).is_file()) else { return fail("This computer has no tar program to unpack the update with.") };
            let done = Command::new(tar).arg("-xzf").arg(&zpath).arg("-C").arg(&out).arg("--no-same-owner").stdin(Stdio::null()).run_output().map_err(|e| e.to_string())?;
            if !done.status.success() {
                return fail("The update archive could not be unpacked.");
            }
            let _ = fs::remove_file(&zpath);
            return finish_folder(info, &out);
        }
        Archive::Zip => {}
    }
    let mut zip = zip::ZipArchive::new(fs::File::open(&zpath).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = entry.enclosed_name() else {
            return fail("The update archive contains an unsafe path.");
        };
        let target = out.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&target).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut f = fs::File::create(&target).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut f).map_err(|e| e.to_string())?;
    }
    drop(zip);
    let _ = fs::remove_file(&zpath);
    finish_folder(info, &out)
}

/// An unpacked release: the folder holding its program (the top or the one folder inside) is noted as ready.
fn finish_folder(info: &Release, out: &Path) -> Result<(), String> {
    let mut folder = out.to_path_buf();
    if program_in(&folder).is_none() {
        let inner = fs::read_dir(out).into_iter().flatten().flatten().map(|e| e.path()).find(|p| program_in(p).is_some());
        match inner {
            Some(p) => folder = p,
            None => {
                clear_stage();
                return Err("The update archive does not contain the program.".into());
            }
        }
    }
    let ch = if info.is_dev { "dev" } else { "stable" };
    write_ready(json!({"version": info.version, "sha256": info.sha256, "channel": ch, "folder": folder.display().to_string()}))
}

/// Swap the staged update in once this process has exited. The caller must exit right after.
pub fn apply(relaunch: bool) -> bool {
    if !paths::packaged() || !installs_itself(this_build()) {
        return false;
    }
    let Some(info) = ready_in(&stage(), appimage().as_deref()) else { return false };
    let sha = info["sha256"].as_str().unwrap_or("");
    if let Some(new) = info["appimage"].as_str() {
        return apply_appimage(Path::new(new), sha, relaunch);
    }
    let Some(folder) = info["folder"].as_str() else { return false };
    let version = info["version"].as_str().unwrap_or("");
    // the new program installs itself, showing a splash (splash.rs); no console programs, so no console windows
    let Some(program) = program_inside(&stage(), Path::new(folder)) else { return false };
    let target = if cfg!(target_os = "macos") {
        let Some(bundle) = mac_app_bundle() else { return false };
        bundle
    } else {
        PATHS.install.clone()
    };
    let mut cmd = Command::new(program);
    cmd.arg("--apply-update").arg(std::process::id().to_string()).arg(&target).arg(version);
    if relaunch {
        cmd.arg("relaunch");
    }
    if sha.len() == 64 {
        cmd.arg("--installed-marker").arg(installed_marker()).arg(sha);
    }
    cmd.current_dir(folder).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    cmd.start().is_ok()
}

/// A Linux AppImage: the downloaded one renamed over the running one (the running copy keeps its open file), then,
/// when asked, started again once this process has ended (so it never meets this copy still closing).
fn apply_appimage(new: &Path, sha: &str, relaunch: bool) -> bool {
    let Some(running) = appimage() else { return false };
    if new != appimage_beside(&running) || !new.is_file() || fs::rename(new, &running).is_err() {
        return false;
    }
    if sha.len() == 64 {
        let _ = fs::write(installed_marker(), json!({"sha256": sha, "version": VERSION}).to_string());
    }
    let _ = fs::remove_dir_all(stage());
    if relaunch {
        let (program, args) = relaunch_after_exit(std::process::id(), &running);
        let _ = Command::new(program).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).start();
    }
    true
}

/// The command that waits for process `pid` to end, then starts `program` (a POSIX shell: the path is passed as an
/// argument, never put into the script's text).
fn relaunch_after_exit(pid: u32, program: &Path) -> (String, Vec<String>) {
    let script = format!("while kill -0 {pid} 2>/dev/null; do sleep 0.2; done; exec \"$0\"");
    ("/bin/sh".into(), vec!["-c".into(), script, program.display().to_string()])
}

/// Remove the download folder left by an installed update. The installer may still be closing, so keep trying
/// for a little while in the background.
pub fn clear_stage_later() {
    thread::spawn(|| {
        for _ in 0..30 {
            clear_stage();
            if !stage().exists() {
                return;
            }
            thread::sleep(Duration::from_secs(1));
        }
    });
}

// ------------------------------------------------------------------ checker
static STATE: Mutex<Option<Value>> = Mutex::new(None);
static BUSY: AtomicBool = AtomicBool::new(false);
static APPLYING: AtomicBool = AtomicBool::new(false);
static LAST_GH_DEV_CHECK: Mutex<Option<std::time::Instant>> = Mutex::new(None);

fn with_state<T>(f: impl FnOnce(&mut Value) -> T) -> T {
    let mut guard = STATE.lock().unwrap();
    let state = guard.get_or_insert_with(|| {
        let cfg = paths::load_config_arc();
        let auto = cfg.get("auto_update").and_then(Value::as_bool).unwrap_or(true);
        let ch = match cfg.get("update_channel").and_then(Value::as_str) {
            Some("dev") => "dev",
            _ => "stable",
        };
        json!({"current": VERSION, "latest": null, "status": "idle", "progress": 0, "notes": "", "error": "", "auto": auto,
               "channel": ch, "can_install": paths::packaged() && installs_itself(this_build()), "page": ""})
    });
    f(state)
}

/// What the window shows about updates.
pub fn state() -> Value {
    with_state(|s| s.clone())
}

fn set(key: &str, value: Value) {
    with_state(|s| s[key] = value);
}

pub fn set_auto(on: bool) {
    set("auto", json!(on));
    paths::update_config(|cfg| cfg.insert("auto_update".into(), json!(on)));
}

fn auto() -> bool {
    state()["auto"].as_bool().unwrap_or(true)
}

pub fn ready() -> bool {
    state()["status"] == "ready"
}

/// Check for a newer release and, when asked to (or when automatic updates are on), download it.
pub fn run(download_too: Option<bool>) {
    run_with(download_too, download_too.is_some());
}

fn run_with(download_too: Option<bool>, force_github: bool) {
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let _lowers = paths::Lowers(&BUSY);
    let prev_status = state()["status"].as_str().unwrap_or("idle").to_string();
    set("status", json!("checking"));
    set("error", json!(""));
    let outcome: Result<&str, String> = (|| {
        let Some(found) = check(force_github)? else {
            return Ok("keep");
        };
        let info = match found {
            Found::Release(r) => Some(r),
            Found::NotForThisSystem { version, page } if newer(&version, VERSION) => {
                set("latest", json!(version));
                set("page", json!(page));
                return Ok(UNAVAILABLE);
            }
            _ => None,
        };
        let is_newer = |i: &Release| -> bool {
            if i.is_dev {
                has_checksum(&i.sha256, i.size) && !i.sha256.eq_ignore_ascii_case(&installed_dev_sha())
            } else {
                newer(&i.version, VERSION)
            }
        };
        let Some(info) = info.filter(is_newer) else {
            if !should_apply_on_startup() && staged_version().is_some() {
                clear_stage();
            }
            return Ok("current");
        };
        let installable = paths::packaged() && can_install_asset(this_build(), &info.name);
        set("can_install", json!(installable));
        set("latest", json!(info.version));
        set("notes", json!(info.notes));
        set("page", json!(info.page));
        let already_staged = if info.is_dev {
            staged_sha().is_some_and(|s| s.eq_ignore_ascii_case(&info.sha256))
        } else {
            staged_version().as_deref() == Some(info.version.as_str())
        };
        if already_staged {
            return Ok("ready");
        }
        if !installable || !download_too.unwrap_or_else(auto) {
            return Ok("available");
        }
        set("status", json!("downloading"));
        set("progress", json!(0));
        download(&info, |f| set("progress", json!((f * 1000.0).round() / 1000.0)))?;
        Ok("ready")
    })();
    match outcome {
        Ok("keep") => set("status", json!(prev_status)),
        Ok("current") => {
            if state()["latest"].is_null() {
                set("latest", json!(VERSION));
            }
            set("status", json!("current"));
        }
        Ok(status) => set("status", json!(status)),
        Err(e) => {
            set("status", json!("error"));
            set("error", json!(e.chars().take(200).collect::<String>()));
        }
    }
}

/// Open the latest release's page (a Mac downloads the new version there). Only a page of the project's own releases.
pub fn open_page() -> bool {
    let page = state()["page"].as_str().unwrap_or("").to_string();
    let pages = repo_pages();
    is_ours(&page, &pages.iter().map(String::as_str).collect::<Vec<_>>()) && paths::open_that(page).is_ok()
}

/// On the `dev` channel with automatic updates enabled, wait until every chat turn is idle, warn the UI so any
/// unsent composer text is stashed, and swap+reopen automatically without requiring a manual reopen.
fn auto_apply_dev_when_idle() {
    if !paths::packaged() || !installs_itself(this_build()) || !auto() || channel() != "dev" || !ready() {
        return;
    }
    if APPLYING.swap(true, Ordering::SeqCst) {
        return;
    }
    thread::spawn(|| {
        let _lowers = paths::Lowers(&APPLYING);
        while crate::agents::agents().iter().any(|a| a.busy()) {
            thread::sleep(Duration::from_secs(5));
            if !ready() || !auto() || channel() != "dev" {
                return;
            }
        }
        let ver = state()["latest"].as_str().unwrap_or("dev").to_string();
        crate::agents::BUS.put("update_restarting", json!({"version": ver}));
        thread::sleep(Duration::from_secs(2));
        if !ready() || !auto() || channel() != "dev" || crate::agents::agents().iter().any(|a| a.busy()) {
            return;
        }
        crate::server::restart_into_update();
    });
}

/// Check now and then for as long as the app is open (every 60s for LAN dev / 5m for GitHub dev, every 6h on `stable`).
pub fn run_forever() {
    // what an older version left in the data folder is never used
    let _ = fs::remove_dir_all(old_stage());
    loop {
        run_with(None, false);
        if ready() && auto() && channel() == "dev" {
            auto_apply_dev_when_idle();
        }
        let wait = if channel() == "dev" { Duration::from_secs(60) } else { Duration::from_secs(6 * 3600) };
        thread::sleep(wait);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_update_may_carry_the_program_under_either_name() {
        let root = paths::test_dir("update-program-in");
        let (new, old, both, none) = (root.join("new"), root.join("old"), root.join("both"), root.join("none"));
        for d in [&new, &old, &both, &none] {
            fs::create_dir_all(d).unwrap();
        }
        let (exe, old_exe) = (paths::EXE_NAME, paths::OLD_EXE_NAME);
        fs::write(new.join(exe), b"").unwrap();
        fs::write(old.join(old_exe), b"").unwrap();
        fs::write(both.join(exe), b"").unwrap();
        fs::write(both.join(old_exe), b"").unwrap();
        assert_eq!(program_in(&new), Some(new.join(exe)));
        assert_eq!(program_in(&old), Some(old.join(old_exe)), "a release from before the rename");
        assert_eq!(program_in(&both), Some(both.join(exe)), "the new name first");
        assert_eq!(program_in(&none), None);
        assert_eq!((paths::APP, paths::DATA_DIR), ("fridae", "Fridae Studios"));
        assert_eq!(paths::EXE_NAME, if cfg!(windows) { "Fridae.exe" } else { "Fridae" });
    }

    fn release(names: &[&str]) -> Vec<Value> {
        names.iter().map(|n| json!({"name": n})).collect()
    }

    fn picked(assets: &[Value], build: Build, arch: &str) -> Option<String> {
        pick_asset(assets, build, arch).map(|a| a["name"].as_str().unwrap().to_string())
    }

    #[test]
    fn each_system_takes_its_own_release_file() {
        let all = release(&["Fridae-linux-x86_64.tar.gz", "Fridae-macOS.dmg", "Fridae-linux-aarch64.AppImage", "Fridae-linux-x86_64.AppImage", "Fridae.zip"]);
        assert_eq!(picked(&all, Build::Windows, "x86_64").as_deref(), Some("Fridae.zip"), "Windows: Fridae.zip wherever it is in the list");
        assert_eq!(picked(&all, Build::Mac, "aarch64").as_deref(), Some("Fridae-macOS.dmg"));
        assert_eq!(picked(&all, Build::Mac, "x86_64"), None, "the disk image is Apple silicon's only: an Intel Mac is told none is out for it");
        assert_eq!(picked(&release(&["Fridae-macOS-x86_64.dmg", "Fridae-macOS.dmg"]), Build::Mac, "x86_64").as_deref(), Some("Fridae-macOS-x86_64.dmg"));
        assert_eq!(picked(&release(&["Fridae-macOS-universal.dmg"]), Build::Mac, "x86_64").as_deref(), Some("Fridae-macOS-universal.dmg"));
        assert_eq!(picked(&all, Build::LinuxAppImage, "x86_64").as_deref(), Some("Fridae-linux-x86_64.AppImage"), "its own processor");
        assert_eq!(picked(&all, Build::LinuxAppImage, "aarch64").as_deref(), Some("Fridae-linux-aarch64.AppImage"));
        assert_eq!(picked(&all, Build::LinuxTar, "x86_64").as_deref(), Some("Fridae-linux-x86_64.tar.gz"));
        assert_eq!(picked(&all, Build::LinuxTar, "aarch64"), None, "no .tar.gz for this processor: nothing, never another's");
    }

    #[test]
    fn the_linux_app_never_takes_the_server_build() {
        let all = release(&["Fridae-linux-x86_64-headless.tar.gz", "Fridae-linux-x86_64.tar.gz"]);
        assert_eq!(picked(&all, Build::LinuxTar, "x86_64").as_deref(), Some("Fridae-linux-x86_64.tar.gz"), "the headless one comes first in the list");
        assert_eq!(picked(&release(&["Fridae-linux-x86_64-headless.tar.gz"]), Build::LinuxTar, "x86_64"), None);
    }

    #[test]
    fn a_renamed_repo_is_still_ours_under_either_name_and_no_one_elses_is() {
        // the repo went from aprilfridae/fridae-studios to aprilfridae/fridae on 2026-12-01: GitHub forwards the old
        // name's questions, and its answers carry the new name. Copies from before the rename only knew the old one.
        let ours: &[&str] = &["https://github.com/me/new/", "https://github.com/me/old/"];
        let rel = |repo: &str| json!({"tag_name": "v9.9.9", "html_url": format!("https://github.com/{repo}/releases/tag/v9.9.9"),
            "assets": [{"name": "Fridae.zip", "browser_download_url": format!("https://github.com/{repo}/releases/download/v9.9.9/Fridae.zip"), "size": 5}]});
        for repo in ["me/new", "me/old"] {
            assert!(matches!(release_of(&rel(repo), Build::Windows, "x86_64", ours), Found::Release(r) if r.page.starts_with(&format!("https://github.com/{repo}/"))), "{repo}");
        }
        assert!(matches!(release_of(&rel("me/newer"), Build::Windows, "x86_64", ours), Found::Nothing), "a name that only starts like ours");
        assert!(matches!(release_of(&rel("someone/new"), Build::Windows, "x86_64", ours), Found::Nothing));
        assert!(is_ours("https://github.com/me/old/releases/tag/v1", ours) && !is_ours("https://github.com/me/older/x", ours));
        assert_eq!(repo_pages(), vec![format!("https://github.com/{UPDATE_REPO}/"), format!("https://github.com/{FORMER_REPO}/")]);
    }

    #[test]
    fn a_release_without_this_systems_file_is_named_not_offered() {
        let ours: &[&str] = &["https://github.com/me/app/"];
        let rel = json!({"tag_name": "v9.9.9", "html_url": "https://github.com/me/app/releases/tag/v9.9.9",
                         "assets": [{"name": "Fridae.zip", "browser_download_url": "https://github.com/me/app/releases/download/v9.9.9/Fridae.zip", "size": 5}]});
        for build in [Build::Mac, Build::LinuxAppImage, Build::LinuxTar] {
            match release_of(&rel, build, "x86_64", ours) {
                Found::NotForThisSystem { version, page } => {
                    assert_eq!(version, "9.9.9");
                    assert_eq!(page, "https://github.com/me/app/releases/tag/v9.9.9");
                }
                _ => panic!("{build:?}: the Windows zip is never offered"),
            }
        }
        assert!(matches!(release_of(&rel, Build::Windows, "x86_64", ours), Found::Release(r) if r.name == "Fridae.zip" && r.version == "9.9.9"));
        assert!(matches!(release_of(&json!({"tag_name": "v1", "assets": []}), Build::Windows, "x86_64", ours), Found::NotForThisSystem { .. }));
        assert!(matches!(release_of(&json!({}), Build::Mac, "x86_64", ours), Found::Nothing), "no release at all");
        assert_eq!(UNAVAILABLE, "unavailable");
    }

    #[test]
    fn a_mac_or_linux_copy_never_takes_the_windows_zip() {
        let windows_only = release(&["Fridae.zip"]);
        for build in [Build::Mac, Build::LinuxAppImage, Build::LinuxTar] {
            assert_eq!(picked(&windows_only, build, "x86_64"), None, "{build:?}");
        }
        assert_eq!(picked(&windows_only, Build::Windows, "x86_64").as_deref(), Some("Fridae.zip"));
        // Windows never takes a zip that names another system, even with no Fridae.zip
        assert_eq!(picked(&release(&["Fridae-macOS.zip", "Fridae-linux.zip"]), Build::Windows, "x86_64"), None);
        assert_eq!(picked(&release(&["Fridae-macOS.zip"]), Build::Mac, "aarch64").as_deref(), Some("Fridae-macOS.zip"), "a zip marked as the Mac's is the Mac's");
    }

    #[test]
    fn a_release_file_says_how_it_is_unpacked() {
        assert_eq!(archive_of("Fridae.zip"), Some(Archive::Zip));
        assert_eq!(archive_of("Fridae-linux-x86_64.tar.gz"), Some(Archive::TarGz));
        assert_eq!(archive_of("Fridae-macOS-arm64.tar.gz"), Some(Archive::TarGz));
        assert_eq!(archive_of("Fridae-linux-x86_64.AppImage"), Some(Archive::AppImage));
        assert_eq!(archive_of("Fridae-macOS.dmg"), None, "a Mac's disk image is opened by the user");
        assert!(can_install_asset(Build::Windows, "Fridae.zip"));
        assert!(can_install_asset(Build::LinuxAppImage, "Fridae-linux-x86_64.AppImage"));
        assert!(can_install_asset(Build::LinuxTar, "Fridae-linux-x86_64.tar.gz"));
        assert!(!can_install_asset(Build::Mac, "Fridae-macOS.dmg"), "dmg still opens releases page");
        if !cfg!(target_os = "macos") {
            assert!(can_install_asset(Build::Mac, "Fridae-macOS-arm64.tar.gz"), "macOS tar.gz auto-installs on reopen");
        }
    }

    #[test]
    fn mac_prefers_self_installing_tar_gz_over_dmg_and_dev_releases_manifest_filters_safely() {
        let both = release(&["Fridae-macOS.dmg", "Fridae-macOS-arm64.tar.gz", "Fridae.zip"]);
        assert_eq!(picked(&both, Build::Mac, "aarch64").as_deref(), Some("Fridae-macOS-arm64.tar.gz"));
        assert_eq!(picked(&both, Build::Mac, "x86_64"), None, "Intel Mac never picks arm64 tar.gz or Apple-silicon dmg");
        let intel = release(&["Fridae-macOS-x86_64.tar.gz", "Fridae-macOS-x86_64.dmg"]);
        assert_eq!(picked(&intel, Build::Mac, "x86_64").as_deref(), Some("Fridae-macOS-x86_64.tar.gz"));
        assert!(safe_release_name("Fridae.zip"));
        assert!(safe_release_name("Fridae-macOS-arm64.tar.gz"));
        assert!(safe_release_name("Fridae-linux-x86_64.AppImage"));
        assert!(!safe_release_name("../Fridae.zip"));
        assert!(!safe_release_name(".hidden.zip"));
        assert!(!safe_release_name("secrets.json"));
    }

    /// The manifest is asked for once a minute by every dev-channel machine: each archive is hashed once per change.
    #[test]
    fn dev_releases_manifest_hashes_each_archive_once_per_change() {
        let dir = dev_releases_dir();
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let big = dir.join("Fridae-linux-x86_64.tar.gz");
        fs::write(&big, vec![7u8; 64 << 20]).unwrap();
        fs::write(dir.join("Fridae.zip"), b"zip v1").unwrap();
        let digest = |m: &Value, n: &str| m["assets"].as_array().unwrap().iter().find(|a| a["name"] == n).map(|a| a["digest"].as_str().unwrap().to_string());
        let hashed = || DEV_HASHED.load(Ordering::SeqCst);

        let (h0, t0) = (hashed(), std::time::Instant::now());
        let first = dev_releases_manifest();
        let cold = t0.elapsed();
        assert_eq!(hashed() - h0, 2, "both archives hashed the first time");
        let (h1, t1) = (hashed(), std::time::Instant::now());
        let again = dev_releases_manifest();
        let warm = t1.elapsed();
        assert_eq!(hashed() - h1, 0, "an unchanged archive is never hashed again");
        assert_eq!(first, again);
        eprintln!("dev-releases manifest with a 64 MiB archive: cold {cold:?}, warm {warm:?}");

        // a rewrite (same name and size, new bytes) is noticed and hashed again
        let before = digest(&again, "Fridae.zip");
        fs::write(dir.join("Fridae.zip"), b"zip v2").unwrap();
        let h2 = hashed();
        let changed = dev_releases_manifest();
        assert_eq!(hashed() - h2, 1, "only the changed archive is hashed again");
        assert_ne!(digest(&changed, "Fridae.zip"), before);
        assert_eq!(digest(&changed, "Fridae.zip").unwrap(), format!("sha256:{}", paths::hex(&Sha256::digest(b"zip v2"))));

        // a removed archive leaves the cache too
        fs::remove_file(&big).unwrap();
        assert!(digest(&dev_releases_manifest(), "Fridae-linux-x86_64.tar.gz").is_none());
        assert!(!DEV_DIGESTS.lock().unwrap().as_ref().unwrap().contains_key(&big));
        let _ = fs::remove_dir_all(&dir);
    }

    /// `ready.json` is only believed about a program inside the stage folder: one it names anywhere else (an AI's
    /// file tools could once write that file) is never started.
    #[test]
    fn only_a_program_inside_the_stage_is_ever_started() {
        let root = paths::test_dir("update-ready-in");
        let _ = fs::remove_dir_all(&root);
        let (stage, outside) = (root.join("stage"), root.join("elsewhere"));
        let inner = stage.join("files").join("Fridae-9.9.9");
        for d in [&inner, &outside] {
            fs::create_dir_all(d).unwrap();
            fs::write(d.join(EXE_NAME), b"").unwrap();
        }
        let ready = |v: Value| fs::write(stage.join("ready.json"), v.to_string()).unwrap();
        ready(json!({"version": "9.9.9", "folder": inner.display().to_string()}));
        assert_eq!(ready_in(&stage, None).unwrap()["version"], "9.9.9");
        assert_eq!(program_inside(&stage, &inner), inner.join(EXE_NAME).canonicalize().ok());
        for folder in [outside.clone(), stage.join("files").join("..").join("..").join("elsewhere"), stage.clone()] {
            ready(json!({"version": "9.9.9", "folder": folder.display().to_string()}));
            assert!(ready_in(&stage, None).is_none(), "{}", folder.display());
            assert!(program_inside(&stage, &folder).is_none());
        }
        #[cfg(unix)]
        {
            // a link inside the stage that leads out of it
            std::os::unix::fs::symlink(&outside, stage.join("files").join("link")).unwrap();
            ready(json!({"version": "9.9.9", "folder": stage.join("files").join("link").display().to_string()}));
            assert!(ready_in(&stage, None).is_none(), "a link out of the stage");
        }
        // an AppImage only beside the running one
        let running = root.join("Fridae.AppImage");
        let beside = appimage_beside(&running);
        fs::write(&beside, b"").unwrap();
        ready(json!({"version": "9.9.9", "appimage": beside.display().to_string()}));
        assert!(ready_in(&stage, Some(&running)).is_some());
        assert!(ready_in(&stage, None).is_none(), "not started from an AppImage");
        ready(json!({"version": "9.9.9", "appimage": outside.join(EXE_NAME).display().to_string()}));
        assert!(ready_in(&stage, Some(&running)).is_none());
        assert_eq!(super::stage(), paths::private_dir().join("update"), "out of the AIs' reach");
        assert!(paths::app_protected().iter().any(|(p, folder)| *folder && *p == super::stage()));
    }

    #[test]
    fn a_download_is_kept_only_with_its_checksum_and_exact_size() {
        let sha = "ab".repeat(32);
        assert_eq!(download_ok(&sha, 10, &sha.to_uppercase(), 10), Ok(()));
        assert_eq!(download_ok(&sha, 10, &sha, 9), Err("The download did not match its checksum, so it was thrown away."), "cut short");
        assert_eq!(download_ok(&sha, 10, &sha, 11).is_err(), true, "longer than the release said");
        assert!(download_ok(&sha, 10, &"cd".repeat(32), 10).is_err());
        for (want, size) in [("", 10), ("abc", 10), (sha.as_str(), 0), (sha.as_str(), MOST_DOWNLOAD + 1), (sha.as_str(), u64::MAX)] {
            assert_eq!(download_ok(want, size, want, size), Err(NO_CHECKSUM), "{want:?} {size}: no checksum, never installed");
            assert!(!has_checksum(want, size));
        }
        // (a Unix path: written out from the root, which Windows would not call absolute without a drive)
        assert!(TAR.iter().all(|t| t.starts_with('/')), "tar is never looked up on PATH");
    }

    #[test]
    fn a_new_appimage_waits_hidden_beside_the_running_one_and_starts_after_it_ends() {
        assert_eq!(appimage_beside(Path::new("/apps/Fridae.AppImage")), Path::new("/apps/.Fridae.AppImage.new"));
        let (program, args) = relaunch_after_exit(42, Path::new("/apps/my apps/Fridae.AppImage"));
        assert_eq!(program, "/bin/sh");
        assert_eq!(args, ["-c", "while kill -0 42 2>/dev/null; do sleep 0.2; done; exec \"$0\"", "/apps/my apps/Fridae.AppImage"], "the path is an argument, never in the script");
    }

    #[test]
    fn detached_ed25519_release_signature_is_enforced_when_pubkey_is_set() {
        // Unsigned mode (empty pubkey) permits SHA-256-verified releases.
        assert_eq!(verify_release_signature("", "3.0.28", "Fridae.zip", 10, &"ab".repeat(32), None), Ok(()));
        // With a configured pubkey, missing or invalid signature fails closed.
        let pk = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
        assert_eq!(verify_release_signature(pk, "3.0.28", "Fridae.zip", 10, &"ab".repeat(32), None), Err(BAD_SIGNATURE));
        assert_eq!(verify_release_signature(pk, "3.0.28", "Fridae.zip", 10, &"ab".repeat(32), Some(&"00".repeat(64))), Err(BAD_SIGNATURE));
        // `release_of` picks up matching `<asset>.sig` from the same trusted release host only.
        let rel = json!({
            "tag_name": "v3.0.28",
            "html_url": "https://github.com/me/app/releases/tag/v3.0.28",
            "assets": [
                {"name": "Fridae.zip", "size": 100, "digest": format!("sha256:{}", "ab".repeat(32)), "browser_download_url": "https://github.com/me/app/releases/download/v3.0.28/Fridae.zip"},
                {"name": "Fridae.zip.sig", "size": 129, "browser_download_url": "https://github.com/me/app/releases/download/v3.0.28/Fridae.zip.sig"},
            ]
        });
        match release_of(&rel, Build::Windows, "x86_64", &["https://github.com/me/app/"]) {
            Found::Release(r) => assert_eq!(r.sig_url.as_deref(), Some("https://github.com/me/app/releases/download/v3.0.28/Fridae.zip.sig")),
            _ => panic!("expected release with sig_url"),
        }
    }
}
