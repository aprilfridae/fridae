//! One-click install and automatic updates for the shared Fridae Vault (`aprilfridae/fridae-vault`).
//!
//! Downloads the repository archive over HTTPS (no GitHub sign-in required), verifies
//! `vault-manifest.json` SHA-256 checksums, extracts curated skills into
//! `Knowledge/<Category>/Skills/<slug>/`, tracks provenance in
//! `Knowledge/.fridae-vault/community-vault.json`, and keeps them updated automatically
//! without ever overwriting user-authored skills or personal notes.

use crate::{agents, paths, store_util::err_json};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

pub const DEFAULT_REPO: &str = "aprilfridae/fridae-vault";
pub const DEFAULT_BRANCH: &str = "main";
pub const STATE_FILE: &str = "community-vault.json";
pub const MANAGED_MARKER: &str = ".fridae-vault-managed.json";

const USER_AGENT: &str = "Fridae-Studios-VaultSync/1.0";
const API_TIMEOUT_SECS: u64 = 20;
const DOWNLOAD_TIMEOUT_SECS: u64 = 180;
const MAX_REDIRECTS: usize = 5;
const MAX_ZIP_BYTES: u64 = 250 * 1024 * 1024;
const MAX_SINGLE_FILE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_TOTAL_EXTRACTED_BYTES: u64 = 320 * 1024 * 1024;
const MAX_ARCHIVE_FILES: usize = 10_000;
const STARTUP_CHECK_DELAY_SECS: u64 = 20;
const AUTO_CHECK_INTERVAL_SECS: u64 = 6 * 60 * 60;

static OP_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));
static BUSY: AtomicBool = AtomicBool::new(false);
static WATCHER_STARTED: AtomicBool = AtomicBool::new(false);
static LAST_ERROR: LazyLock<Mutex<Option<String>>> = LazyLock::new(|| Mutex::new(None));

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VaultCategorySummary {
    pub name: String,
    pub count: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VaultSyncState {
    #[serde(default = "default_schema")]
    pub schema_version: u32,
    #[serde(default)]
    pub installed: bool,
    #[serde(default = "default_repo")]
    pub repo: String,
    #[serde(default = "default_branch")]
    pub branch: String,
    #[serde(default = "default_true")]
    pub auto_update: bool,
    #[serde(default)]
    pub installed_sha: Option<String>,
    #[serde(default)]
    pub latest_sha: Option<String>,
    #[serde(default)]
    pub etag: Option<String>,
    #[serde(default)]
    pub skill_count: usize,
    #[serde(default)]
    pub file_count: usize,
    #[serde(default)]
    pub categories: Vec<VaultCategorySummary>,
    /// Installed skill directory relative paths under Knowledge (e.g. `UI and UX/Skills/unslop`).
    #[serde(default)]
    pub skills: Vec<String>,
    /// Tracked vault files relative to Knowledge -> SHA-256 hex digest.
    #[serde(default)]
    pub files: BTreeMap<String, String>,
    #[serde(default)]
    pub skipped_user_skills: Vec<String>,
    #[serde(default)]
    pub installed_at: Option<u64>,
    #[serde(default)]
    pub last_checked_at: Option<u64>,
    #[serde(default)]
    pub last_synced_at: Option<u64>,
}

fn default_schema() -> u32 { 1 }
fn default_true() -> bool { true }
fn default_repo() -> String { DEFAULT_REPO.to_string() }
fn default_branch() -> String { DEFAULT_BRANCH.to_string() }

impl Default for VaultSyncState {
    fn default() -> Self {
        Self {
            schema_version: 1,
            installed: false,
            repo: DEFAULT_REPO.to_string(),
            branch: DEFAULT_BRANCH.to_string(),
            auto_update: true,
            installed_sha: None,
            latest_sha: None,
            etag: None,
            skill_count: 0,
            file_count: 0,
            categories: Vec::new(),
            skills: Vec::new(),
            files: BTreeMap::new(),
            skipped_user_skills: Vec::new(),
            installed_at: None,
            last_checked_at: None,
            last_synced_at: None,
        }
    }
}

#[derive(Debug, Deserialize)]
struct RemoteManifest {
    #[serde(default)]
    files: BTreeMap<String, RemoteManifestFile>,
}

#[derive(Debug, Deserialize)]
struct RemoteManifestFile {
    sha256: String,
    #[allow(dead_code)]
    #[serde(default)]
    size: u64,
}

#[derive(Clone, Debug, Default)]
#[cfg_attr(not(test), allow(dead_code))]
pub struct ApplyReport {
    pub skill_count: usize,
    pub file_count: usize,
    pub written_files: usize,
    pub removed_files: usize,
    pub skipped_user_skills: Vec<String>,
    pub categories: Vec<VaultCategorySummary>,
}

fn knowledge_dir() -> PathBuf {
    paths::PATHS.home.join("Knowledge")
}

fn state_path(know: &Path) -> PathBuf {
    know.join(crate::categories::STATE).join(STATE_FILE)
}

fn load_state(know: &Path) -> VaultSyncState {
    let p = state_path(know);
    fs::read_to_string(&p)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_state(know: &Path, st: &VaultSyncState) -> Result<(), String> {
    let p = state_path(know);
    let bytes = serde_json::to_vec_pretty(st).map_err(|e| format!("Could not serialize vault state: {e}"))?;
    paths::write_atomic_file(&p, &bytes, false).map_err(|e| format!("Could not save vault state: {e}"))
}

fn set_last_error(err: Option<String>) {
    *LAST_ERROR.lock().unwrap_or_else(|e| e.into_inner()) = err;
}

fn last_error() -> Option<String> {
    LAST_ERROR.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Strictly validate a GitHub `owner/repo` slug.
pub fn validate_repo(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_matches('/');
    let mut parts = trimmed.split('/');
    let (Some(owner), Some(repo), None) = (parts.next(), parts.next(), parts.next()) else {
        return Err("Vault repository must be in `owner/repo` format.".into());
    };
    let ok_seg = |s: &str| {
        !s.is_empty()
            && s.len() <= 100
            && !s.starts_with('.')
            && !s.ends_with('.')
            && !s.contains("..")
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    if !ok_seg(owner) || !ok_seg(repo) {
        return Err("Vault repository name contains invalid characters.".into());
    }
    Ok(format!("{owner}/{repo}"))
}

/// Strictly validate a Git branch name.
pub fn validate_branch(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 128
        || trimmed.starts_with('-')
        || trimmed.starts_with('/')
        || trimmed.ends_with('/')
        || trimmed.contains("..")
        || trimmed.contains('\\')
        || !trimmed.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/'))
    {
        return Err("Invalid vault branch name.".into());
    }
    Ok(trimmed.to_string())
}

fn validate_github_url(url: &str) -> Result<(), String> {
    let rest = url.strip_prefix("https://").ok_or_else(|| "Only HTTPS GitHub URLs are permitted.".to_string())?;
    let host = rest.split('/').next().unwrap_or("").to_ascii_lowercase();
    if !matches!(
        host.as_str(),
        "github.com" | "api.github.com" | "codeload.github.com" | "raw.githubusercontent.com" | "objects.githubusercontent.com"
    ) {
        return Err(format!("Blocked non-GitHub host `{host}`."));
    }
    Ok(())
}

pub(crate) fn build_http_agent(timeout_secs: u64) -> ureq::Agent {
    use ureq::tls::{TlsConfig, TlsProvider};
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(timeout_secs)))
        .http_status_as_error(false)
        .max_redirects(0)
        .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).build())
        .build()
        .into()
}

static API_AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| build_http_agent(API_TIMEOUT_SECS));
static DL_AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| build_http_agent(DOWNLOAD_TIMEOUT_SECS));

fn http_agent(timeout_secs: u64) -> ureq::Agent {
    if timeout_secs <= API_TIMEOUT_SECS {
        API_AGENT.clone()
    } else if timeout_secs == DOWNLOAD_TIMEOUT_SECS {
        DL_AGENT.clone()
    } else {
        build_http_agent(timeout_secs)
    }
}

fn fetch_url_to_bytes(url: &str, accept: &str, etag: Option<&str>, max_bytes: u64, timeout_secs: u64) -> Result<(u16, Option<String>, Vec<u8>), String> {
    let mut current = url.to_string();
    validate_github_url(&current)?;
    let agent = http_agent(timeout_secs);

    for hop in 0..=MAX_REDIRECTS {
        let mut req = agent.get(&current).header("User-Agent", USER_AGENT).header("Accept", accept);
        if current.starts_with("https://api.github.com/") {
            req = req.header("X-GitHub-Api-Version", "2022-11-28");
            if let Some(et) = etag.filter(|s| !s.trim().is_empty()) {
                req = req.header("If-None-Match", et);
            }
        }
        let mut resp = req.call().map_err(|e| format!("Network request failed: {e}"))?;
        let status = resp.status().as_u16();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            if hop == MAX_REDIRECTS {
                return Err("Too many HTTP redirects while contacting GitHub.".into());
            }
            let loc = resp
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| format!("Redirect ({status}) missing Location header."))?;
            validate_github_url(loc)?;
            current = loc.to_string();
            continue;
        }
        let resp_etag = resp.headers().get("etag").and_then(|v| v.to_str().ok()).map(str::to_string);
        if status == 304 {
            return Ok((304, resp_etag, Vec::new()));
        }
        let mut out = Vec::new();
        resp.body_mut()
            .as_reader()
            .take(max_bytes + 1)
            .read_to_end(&mut out)
            .map_err(|e| format!("Failed reading GitHub response: {e}"))?;
        if out.len() as u64 > max_bytes {
            return Err("Vault response exceeded size limit.".into());
        }
        return Ok((status, resp_etag, out));
    }
    Err("Too many redirects.".into())
}

fn download_archive_to_file(repo: &str, git_ref: &str, dest: &Path) -> Result<(), String> {
    let url = if git_ref.len() == 40 && git_ref.bytes().all(|b| b.is_ascii_hexdigit()) {
        format!("https://codeload.github.com/{repo}/zip/{git_ref}")
    } else {
        format!("https://codeload.github.com/{repo}/zip/refs/heads/{git_ref}")
    };
    let mut current = url;
    validate_github_url(&current)?;
    let agent = http_agent(DOWNLOAD_TIMEOUT_SECS);

    for hop in 0..=MAX_REDIRECTS {
        let mut resp = agent
            .get(&current)
            .header("User-Agent", USER_AGENT)
            .header("Accept", "application/zip, application/octet-stream")
            .call()
            .map_err(|e| format!("Could not download Fridae Vault archive: {e}"))?;
        let status = resp.status().as_u16();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            if hop == MAX_REDIRECTS {
                return Err("Too many redirects while downloading Fridae Vault.".into());
            }
            let loc = resp
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| "Redirect missing Location header.".to_string())?;
            validate_github_url(loc)?;
            current = loc.to_string();
            continue;
        }
        if status != 200 {
            return Err(format!("GitHub returned HTTP {status} when downloading Fridae Vault."));
        }
        let mut f = fs::File::create(dest).map_err(|e| format!("Could not create temp archive: {e}"))?;
        let mut reader = resp.body_mut().as_reader().take(MAX_ZIP_BYTES + 1);
        let copied = io::copy(&mut reader, &mut f).map_err(|e| format!("Download interrupted: {e}"))?;
        if copied > MAX_ZIP_BYTES {
            let _ = fs::remove_file(dest);
            return Err("Fridae Vault archive exceeds the 250 MB safety limit.".into());
        }
        f.flush().map_err(|e| format!("Could not flush downloaded archive: {e}"))?;
        return Ok(());
    }
    Err("Too many redirects.".into())
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex_lower(&hasher.finalize())
}

fn sha256_file(path: &Path) -> Option<String> {
    let mut f = fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 16 * 1024];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(hex_lower(&hasher.finalize()))
}

/// Check the remote GitHub repository's HEAD commit SHA for `repo`/`branch`.
/// Returns `(sha, new_etag)` or `Ok((prev_sha, prev_etag))` on HTTP 304 Not Modified.
pub fn fetch_remote_sha(repo: &str, branch: &str, prev_etag: Option<&str>, prev_sha: Option<&str>) -> Result<(String, Option<String>), String> {
    let url = format!("https://api.github.com/repos/{repo}/commits/{branch}");
    let (status, etag, body) = fetch_url_to_bytes(&url, "application/vnd.github.sha", prev_etag, 64 * 1024, API_TIMEOUT_SECS)?;
    if status == 304 {
        if let Some(sha) = prev_sha {
            return Ok((sha.to_string(), etag.or_else(|| prev_etag.map(str::to_string))));
        }
    }
    if status == 200 {
        let sha = String::from_utf8_lossy(&body).trim().to_string();
        if (7..=40).contains(&sha.len()) && sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok((sha, etag));
        }
        return Err("GitHub returned an unexpected commit SHA.".into());
    }
    // Fallback to raw vault-manifest.json hash when GitHub API is rate-limited (403/429).
    if status == 403 || status == 429 {
        let raw_url = format!("https://raw.githubusercontent.com/{repo}/{branch}/vault-manifest.json");
        let (rstat, _, rbody) = fetch_url_to_bytes(&raw_url, "application/json", None, 4 * 1024 * 1024, API_TIMEOUT_SECS)?;
        if rstat == 200 && !rbody.is_empty() {
            return Ok((format!("manifest-{}", &sha256_hex(&rbody)[..16]), None));
        }
    }
    Err(format!("Could not check {repo} updates (GitHub HTTP {status})."))
}

/// Parse a relative path inside the GitHub zip archive (after stripping the top-level repo folder)
/// into `(category, slug, rel_under_knowledge)` if it belongs to `vault/<Category>/Skills/<slug>/<subpath>`.
fn parse_vault_skill_path(stripped: &Path) -> Option<(String, String, String)> {
    let mut comps: Vec<String> = Vec::new();
    for c in stripped.components() {
        match c {
            Component::Normal(os) => {
                let s = os.to_str()?;
                if s.is_empty() || s.contains('\0') {
                    return None;
                }
                comps.push(s.to_string());
            }
            _ => return None,
        }
    }
    // Must be: vault / <Category> / Skills / <slug> / <file...>
    if comps.len() < 5 || comps[0] != "vault" || comps[2] != "Skills" {
        return None;
    }
    let category = &comps[1];
    let slug = &comps[3];
    if category.starts_with('.') || slug.starts_with('.') {
        return None;
    }
    for seg in &comps[4..] {
        if seg == "__pycache__" || seg == ".git" || seg == ".DS_Store" || seg == ".fridae-source.json" || seg == MANAGED_MARKER {
            return None;
        }
    }
    let rel = comps[1..].join("/");
    Some((category.clone(), slug.clone(), rel))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    paths::write_atomic_file(path, bytes, false).map_err(|e| format!("Could not write {}: {e}", path.display()))
}

fn is_full_commit_sha(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Verify that `rel` stays strictly inside `canon_know` and that no existing ancestor or target is a symlink.
fn confined_path_no_symlinks(canon_know: &Path, rel: &str) -> Result<PathBuf, String> {
    let mut cur = canon_know.to_path_buf();
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(seg) => {
                cur.push(seg);
                if let Ok(meta) = fs::symlink_metadata(&cur) {
                    if meta.file_type().is_symlink() {
                        return Err(format!("Refusing to write through symlink `{rel}`."));
                    }
                }
            }
            _ => return Err(format!("Unsafe path `{rel}`.")),
        }
    }
    if !cur.starts_with(canon_know) {
        return Err(format!("Path `{rel}` escapes the Knowledge folder."));
    }
    Ok(cur)
}

/// Safely extract a downloaded Fridae Vault `.zip` archive into `know` (`Knowledge/`),
/// requiring a valid `vault-manifest.json`, verifying every file before touching disk,
/// enforcing symlink-free confinement inside `Knowledge/`, preserving user-authored and
/// locally edited files, and pruning only untouched obsolete vault-managed files.
pub fn apply_archive_in(
    know: &Path,
    zip_path: &Path,
    repo: &str,
    branch: &str,
    commit_sha: &str,
    overwrite_user_collisions: bool,
) -> Result<(VaultSyncState, ApplyReport), String> {
    fs::create_dir_all(know).map_err(|e| format!("Could not create Knowledge folder: {e}"))?;
    let canon_know = fs::canonicalize(know).map_err(|e| format!("Could not resolve Knowledge folder: {e}"))?;
    let prev = load_state(&canon_know);
    let prev_skills: BTreeSet<String> = prev.skills.iter().cloned().collect();

    let file = fs::File::open(zip_path).map_err(|e| format!("Could not open vault archive: {e}"))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("Invalid vault archive: {e}"))?;
    if archive.len() > MAX_ARCHIVE_FILES {
        return Err("Vault archive contains too many entries.".into());
    }

    // Pass 1 (fail-closed): Require a valid `vault-manifest.json` at the root of the archive.
    let mut manifest: Option<RemoteManifest> = None;
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|e| format!("Archive read error: {e}"))?;
        if entry.is_dir() || entry.is_symlink() {
            continue;
        }
        let Some(enclosed) = entry.enclosed_name() else {
            return Err("Vault archive contains an unsafe path.".into());
        };
        let mut it = enclosed.components();
        let _root = it.next();
        let rest: PathBuf = it.collect();
        if rest == Path::new("vault-manifest.json") {
            let mut buf = Vec::new();
            entry.take(8 * 1024 * 1024).read_to_end(&mut buf).map_err(|e| format!("Could not read vault-manifest.json: {e}"))?;
            let parsed: RemoteManifest = serde_json::from_slice(&buf)
                .map_err(|e| format!("Malformed vault-manifest.json: {e}"))?;
            manifest = Some(parsed);
            break;
        }
    }
    let manifest = manifest.ok_or_else(|| "Vault archive is missing a valid vault-manifest.json.".to_string())?;
    if manifest.files.is_empty() {
        return Err("Vault manifest lists no files.".into());
    }

    // Pass 2 (stream-stage & verify ALL entries on disk with <1 MB RSS before modifying Knowledge/).
    struct StageGuard(PathBuf);
    impl Drop for StageGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    let stage_root = canon_know
        .join(crate::categories::STATE)
        .join(format!("staging-{}", crate::remote_common::random_hex(6)));
    fs::create_dir_all(&stage_root).map_err(|e| format!("Could not create vault staging dir: {e}"))?;
    let _stage_guard = StageGuard(stage_root.clone());

    struct StagedEntry {
        category: String,
        slug: String,
        skill_rel: String,
        rel_under_know: String,
        digest: String,
        staged_path: PathBuf,
    }

    let mut total_extracted: u64 = 0;
    let mut staged: Vec<StagedEntry> = Vec::new();
    let mut copy_buf = vec![0u8; 32 * 1024];

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| format!("Archive read error: {e}"))?;
        if entry.is_dir() {
            continue;
        }
        if entry.is_symlink() {
            return Err("Vault archive contains a disallowed symlink entry.".into());
        }
        let Some(enclosed) = entry.enclosed_name() else {
            return Err("Vault archive contains an unsafe path.".into());
        };
        let mut it = enclosed.components();
        let _root = it.next(); // strip top-level `fridae-vault-<ref>/`
        let stripped: PathBuf = it.collect();
        let Some((category, slug, rel_under_know)) = parse_vault_skill_path(&stripped) else {
            continue;
        };

        let expected = manifest
            .files
            .get(&rel_under_know)
            .ok_or_else(|| format!("Unlisted file `{rel_under_know}` is not present in vault-manifest.json."))?;

        if entry.size() > MAX_SINGLE_FILE_BYTES {
            return Err(format!("Vault file `{rel_under_know}` exceeds maximum allowed file size."));
        }
        // Pre-validate symlink-free destination confinement before any writes.
        let _ = confined_path_no_symlinks(&canon_know, &rel_under_know)?;

        let staged_path = stage_root.join(format!("{:06}.bin", staged.len()));
        let mut out_file = fs::File::create(&staged_path)
            .map_err(|e| format!("Could not create staged file for `{rel_under_know}`: {e}"))?;
        let mut hasher = Sha256::new();
        let mut entry_bytes: u64 = 0;
        let mut limited = (&mut entry).take(MAX_SINGLE_FILE_BYTES + 1);
        loop {
            let n = limited
                .read(&mut copy_buf)
                .map_err(|e| format!("Could not extract `{rel_under_know}`: {e}"))?;
            if n == 0 {
                break;
            }
            entry_bytes = entry_bytes.saturating_add(n as u64);
            if entry_bytes > MAX_SINGLE_FILE_BYTES {
                return Err(format!("Vault file `{rel_under_know}` exceeded maximum allowed size."));
            }
            total_extracted = total_extracted.saturating_add(n as u64);
            if total_extracted > MAX_TOTAL_EXTRACTED_BYTES {
                return Err("Vault archive exceeded maximum extracted size limit.".into());
            }
            hasher.update(&copy_buf[..n]);
            out_file
                .write_all(&copy_buf[..n])
                .map_err(|e| format!("Could not stage `{rel_under_know}`: {e}"))?;
        }
        drop(out_file);

        let digest = hex_lower(&hasher.finalize());
        if !expected.sha256.eq_ignore_ascii_case(&digest) {
            return Err(format!("Integrity check failed for `{rel_under_know}`."));
        }

        staged.push(StagedEntry {
            skill_rel: format!("{category}/Skills/{slug}"),
            category,
            slug,
            rel_under_know,
            digest,
            staged_path,
        });
    }

    if staged.is_empty() {
        return Err("Vault archive contained no verified skills.".into());
    }

    // Pass 3 (pre-scan for collisions & local user edits so multi-file managed skills are never half-updated
    // or pruned when a user edited one file inside them, then apply verified files atomically).
    let mut new_files: BTreeMap<String, String> = BTreeMap::new();
    let mut installed_skills: BTreeMap<String, (String, String)> = BTreeMap::new();
    let mut skipped_skills: BTreeSet<String> = BTreeSet::new();
    let mut locally_edited_skills: BTreeMap<String, (String, String)> = BTreeMap::new();
    let mut written_files: usize = 0;

    if !overwrite_user_collisions {
        for item in &staged {
            let skill_dir = confined_path_no_symlinks(&canon_know, &item.skill_rel)?;
            if !prev_skills.contains(&item.skill_rel)
                && skill_dir.exists()
                && !skill_dir.join(MANAGED_MARKER).exists()
            {
                skipped_skills.insert(item.skill_rel.clone());
                continue;
            }
            if prev_skills.contains(&item.skill_rel)
                && let Some(prev_sha) = prev.files.get(&item.rel_under_know)
            {
                let target = confined_path_no_symlinks(&canon_know, &item.rel_under_know)?;
                if target.is_file()
                    && let Some(current_sha) = sha256_file(&target)
                    && current_sha != *prev_sha
                    && current_sha != item.digest
                {
                    locally_edited_skills.insert(item.skill_rel.clone(), (item.category.clone(), item.slug.clone()));
                }
            }
        }
        // Carry forward every previously tracked file of a locally edited skill so pruning never deletes siblings.
        for (skill_rel, meta) in &locally_edited_skills {
            skipped_skills.insert(skill_rel.clone());
            installed_skills.insert(skill_rel.clone(), meta.clone());
            let prefix = format!("{skill_rel}/");
            for (old_rel, old_sha) in &prev.files {
                if old_rel.starts_with(&prefix) {
                    new_files.insert(old_rel.clone(), old_sha.clone());
                }
            }
        }
    }

    for item in staged {
        if skipped_skills.contains(&item.skill_rel) {
            continue;
        }
        let target = confined_path_no_symlinks(&canon_know, &item.rel_under_know)?;
        let on_disk_sha = if target.is_file() { sha256_file(&target) } else { None };
        let unchanged = on_disk_sha.as_deref() == Some(item.digest.as_str());
        if !unchanged {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("Could not create folder `{}`: {e}", parent.display()))?;
            }
            if fs::rename(&item.staged_path, &target).is_err() {
                #[cfg(windows)]
                {
                    let _ = fs::remove_file(&target);
                }
                if fs::rename(&item.staged_path, &target).is_err() {
                    let bytes = fs::read(&item.staged_path)
                        .map_err(|e| format!("Could not read staged file: {e}"))?;
                    write_atomic(&target, &bytes)?;
                }
            }
            written_files += 1;
        }

        new_files.insert(item.rel_under_know, item.digest);
        installed_skills.insert(item.skill_rel, (item.category, item.slug));
    }

    // Write `.fridae-vault-managed.json` marker in each installed skill directory.
    let now = paths::now_secs() as u64;
    for (skill_rel, (cat, slug)) in &installed_skills {
        let marker_rel = format!("{skill_rel}/{MANAGED_MARKER}");
        let marker_path = confined_path_no_symlinks(&canon_know, &marker_rel)?;
        let marker = json!({
            "schema_version": 1,
            "managed_by": "fridae-vault",
            "repo": repo,
            "branch": branch,
            "commit_sha": commit_sha,
            "category": cat,
            "slug": slug,
            "synced_at": now,
        });
        let bytes = serde_json::to_vec_pretty(&marker).unwrap_or_default();
        write_atomic(&marker_path, &bytes)?;
    }

    // Prune files removed from the vault since the previous install, ONLY if confined and untouched by the user.
    let mut removed_files = 0usize;
    for (old_rel, old_sha) in &prev.files {
        if new_files.contains_key(old_rel) {
            continue;
        }
        if let Ok(target) = confined_path_no_symlinks(&canon_know, old_rel)
            && target.is_file()
            && sha256_file(&target).as_deref() == Some(old_sha.as_str())
            && fs::remove_file(&target).is_ok()
        {
            removed_files += 1;
            if let Some(parent) = target.parent() {
                prune_empty_dirs(parent, &canon_know);
            }
        }
    }
    // Clean up obsolete managed skill markers and empty directories.
    for old_skill in &prev_skills {
        if installed_skills.contains_key(old_skill) {
            continue;
        }
        if let Ok(dir) = confined_path_no_symlinks(&canon_know, old_skill) {
            let marker = dir.join(MANAGED_MARKER);
            if marker.is_file() {
                let _ = fs::remove_file(&marker);
                prune_empty_dirs(&dir, &canon_know);
            }
        }
    }

    // Build category summaries.
    let mut cat_counts: BTreeMap<String, usize> = BTreeMap::new();
    for (cat, _) in installed_skills.values() {
        *cat_counts.entry(cat.clone()).or_insert(0) += 1;
    }
    let categories: Vec<VaultCategorySummary> = cat_counts
        .into_iter()
        .map(|(name, count)| VaultCategorySummary { name, count })
        .collect();

    let next_state = VaultSyncState {
        schema_version: 1,
        installed: true,
        repo: repo.to_string(),
        branch: branch.to_string(),
        auto_update: if prev.installed { prev.auto_update } else { true },
        installed_sha: Some(commit_sha.to_string()),
        latest_sha: Some(commit_sha.to_string()),
        etag: prev.etag,
        skill_count: installed_skills.len(),
        file_count: new_files.len(),
        categories: categories.clone(),
        skills: installed_skills.keys().cloned().collect(),
        files: new_files,
        skipped_user_skills: skipped_skills.into_iter().collect(),
        installed_at: Some(prev.installed_at.unwrap_or(now)),
        last_checked_at: Some(now),
        last_synced_at: Some(now),
    };
    save_state(&canon_know, &next_state)?;

    let report = ApplyReport {
        skill_count: next_state.skill_count,
        file_count: next_state.file_count,
        written_files,
        removed_files,
        skipped_user_skills: next_state.skipped_user_skills.clone(),
        categories,
    };
    Ok((next_state, report))
}

fn prune_empty_dirs(start: &Path, stop_at: &Path) {
    let mut cur = start.to_path_buf();
    while cur.starts_with(stop_at) && cur != stop_at {
        if fs::remove_dir(&cur).is_err() {
            break;
        }
        let Some(parent) = cur.parent() else { break };
        cur = parent.to_path_buf();
    }
}

/// Safely uninstall only untouched vault-managed files by moving them to `Knowledge/.trash/fridae-vault-<ts>/`.
/// Never touches user-authored skills, locally modified files, untracked files, or personal notes.
pub fn uninstall_in(know: &Path) -> Result<(VaultSyncState, usize), String> {
    let canon_know = fs::canonicalize(know).unwrap_or_else(|_| know.to_path_buf());
    let prev = load_state(&canon_know);
    let trash_rel_prefix = format!(".trash/fridae-vault-{}", paths::now_secs() as u64);
    let _ = confined_path_no_symlinks(&canon_know, &trash_rel_prefix)?;
    let mut touched_skills: BTreeSet<String> = BTreeSet::new();

    for (rel, expected_sha) in &prev.files {
        let Ok(target) = confined_path_no_symlinks(&canon_know, rel) else { continue };
        if !target.is_file() || sha256_file(&target).as_deref() != Some(expected_sha.as_str()) {
            continue;
        }
        let Ok(dest) = confined_path_no_symlinks(&canon_know, &format!("{trash_rel_prefix}/{rel}")) else { continue };
        if let Some(parent) = dest.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if fs::rename(&target, &dest).is_ok() {
            let mut comps = Path::new(rel).components();
            if let (Some(Component::Normal(c)), Some(Component::Normal(s)), Some(Component::Normal(slug))) = (comps.next(), comps.next(), comps.next())
                && s == "Skills"
            {
                touched_skills.insert(format!("{}/Skills/{}", c.to_string_lossy(), slug.to_string_lossy()));
            }
            if let Some(parent) = target.parent() {
                prune_empty_dirs(parent, &canon_know);
            }
        }
    }

    for skill_rel in &prev.skills {
        if let Ok(dir) = confined_path_no_symlinks(&canon_know, skill_rel) {
            let marker = dir.join(MANAGED_MARKER);
            if marker.is_file() {
                let _ = fs::remove_file(&marker);
                prune_empty_dirs(&dir, &canon_know);
            }
        }
    }
    let removed = touched_skills.len();

    let cleared = VaultSyncState {
        schema_version: 1,
        installed: false,
        repo: prev.repo,
        branch: prev.branch,
        auto_update: false,
        installed_sha: None,
        latest_sha: prev.latest_sha,
        etag: prev.etag,
        skill_count: 0,
        file_count: 0,
        categories: Vec::new(),
        skills: Vec::new(),
        files: BTreeMap::new(),
        skipped_user_skills: Vec::new(),
        installed_at: None,
        last_checked_at: prev.last_checked_at,
        last_synced_at: None,
    };
    save_state(&canon_know, &cleared)?;
    Ok((cleared, removed))
}

struct BusyGuard;
impl BusyGuard {
    fn acquire() -> Self {
        BUSY.store(true, Ordering::SeqCst);
        Self
    }
}
impl Drop for BusyGuard {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::SeqCst);
    }
}

fn status_payload(st: &VaultSyncState) -> Value {
    let update_available = st.installed
        && match (&st.installed_sha, &st.latest_sha) {
            (Some(i), Some(l)) => i != l,
            _ => false,
        };
    let short = |s: &Option<String>| {
        s.as_deref().map(|x| x.strip_prefix("manifest-").unwrap_or(x).chars().take(7).collect::<String>())
    };
    json!({
        "ok": true,
        "installed": st.installed,
        "repo": st.repo,
        "branch": st.branch,
        "url": format!("https://github.com/{}", st.repo),
        "auto_update": st.auto_update,
        "installed_sha": st.installed_sha,
        "installed_short": short(&st.installed_sha),
        "latest_sha": st.latest_sha,
        "latest_short": short(&st.latest_sha),
        "update_available": update_available,
        "skill_count": st.skill_count,
        "file_count": st.file_count,
        "categories": st.categories,
        "skipped_user_skills": st.skipped_user_skills,
        "installed_at": st.installed_at,
        "last_checked_at": st.last_checked_at,
        "last_synced_at": st.last_synced_at,
        "busy": BUSY.load(Ordering::SeqCst),
        "error": last_error(),
    })
}

pub fn status() -> Value {
    let know = knowledge_dir();
    let st = load_state(&know);
    status_payload(&st)
}

fn emit_changed(st: &VaultSyncState, warm_skills: bool) {
    agents::BUS.put("vault_sync", status_payload(st));
    if warm_skills {
        thread::spawn(|| crate::skills::warm(None));
    }
}

fn install_or_update_in(
    know: &Path,
    repo_override: Option<&str>,
    branch_override: Option<&str>,
    overwrite: bool,
    known_remote: Option<(String, Option<String>)>,
) -> Result<(VaultSyncState, ApplyReport), String> {
    let prev = load_state(know);
    let repo = match repo_override.map(str::trim).filter(|s| !s.is_empty()) {
        Some(r) => validate_repo(r)?,
        None => validate_repo(&prev.repo).unwrap_or_else(|_| DEFAULT_REPO.to_string()),
    };
    let branch = match branch_override.map(str::trim).filter(|s| !s.is_empty()) {
        Some(b) => validate_branch(b)?,
        None => validate_branch(&prev.branch).unwrap_or_else(|_| DEFAULT_BRANCH.to_string()),
    };

    let (remote_sha, etag) = match known_remote {
        Some(pair) => pair,
        None => fetch_remote_sha(&repo, &branch, None, prev.installed_sha.as_deref())?,
    };
    let download_ref = if is_full_commit_sha(&remote_sha) { remote_sha.as_str() } else { branch.as_str() };
    let tmp_zip = std::env::temp_dir().join(format!("fridae-vault-{}.zip", paths::random_hex(4)));
    let dl = download_archive_to_file(&repo, download_ref, &tmp_zip);
    if let Err(e) = dl {
        let _ = fs::remove_file(&tmp_zip);
        return Err(e);
    }
    let applied = apply_archive_in(know, &tmp_zip, &repo, &branch, &remote_sha, overwrite);
    let _ = fs::remove_file(&tmp_zip);
    let (mut next, report) = applied?;
    next.etag = etag;
    save_state(know, &next)?;
    Ok((next, report))
}

fn check_updates_in(know: &Path) -> Result<VaultSyncState, String> {
    let mut st = load_state(know);
    let repo = validate_repo(&st.repo).unwrap_or_else(|_| DEFAULT_REPO.to_string());
    let branch = validate_branch(&st.branch).unwrap_or_else(|_| DEFAULT_BRANCH.to_string());
    let (latest_sha, etag) = fetch_remote_sha(&repo, &branch, st.etag.as_deref(), st.latest_sha.as_deref().or(st.installed_sha.as_deref()))?;
    st.latest_sha = Some(latest_sha);
    st.etag = etag;
    st.last_checked_at = Some(paths::now_secs() as u64);
    save_state(know, &st)?;
    Ok(st)
}

/// Handle `POST /api/vault-sync` actions: `install`, `update`, `check`, `set_auto_update`, `uninstall`.
pub fn handle(body: &Value) -> Value {
    let action = body["action"].as_str().unwrap_or("").trim().to_ascii_lowercase();
    let know = knowledge_dir();
    match action.as_str() {
        "install" | "update" => {
            let _guard = OP_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let _busy = BusyGuard::acquire();
            set_last_error(None);
            let repo = body["repo"].as_str();
            let branch = body["branch"].as_str();
            let overwrite = body["overwrite"].as_bool().unwrap_or(false);
            let res = install_or_update_in(&know, repo, branch, overwrite, None);
            drop(_busy);
            match res {
                Ok((st, report)) => {
                    emit_changed(&st, report.written_files > 0 || report.removed_files > 0);
                    let mut v = status_payload(&st);
                    v["written_files"] = json!(report.written_files);
                    v["removed_files"] = json!(report.removed_files);
                    v
                }
                Err(e) => {
                    set_last_error(Some(e.clone()));
                    let st = load_state(&know);
                    emit_changed(&st, false);
                    err_json(e)
                }
            }
        }
        "check" => {
            let _guard = OP_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let _busy = BusyGuard::acquire();
            set_last_error(None);
            let res = check_updates_in(&know);
            drop(_busy);
            match res {
                Ok(st) => {
                    emit_changed(&st, false);
                    status_payload(&st)
                }
                Err(e) => {
                    set_last_error(Some(e.clone()));
                    err_json(e)
                }
            }
        }
        "set_auto_update" => {
            let _guard = OP_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let mut st = load_state(&know);
            let on = body["enabled"].as_bool().or_else(|| body["auto_update"].as_bool()).unwrap_or(true);
            st.auto_update = on;
            if let Err(e) = save_state(&know, &st) {
                return err_json(e);
            }
            emit_changed(&st, false);
            status_payload(&st)
        }
        "uninstall" => {
            let _guard = OP_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let _busy = BusyGuard::acquire();
            set_last_error(None);
            let res = uninstall_in(&know);
            drop(_busy);
            match res {
                Ok((st, removed)) => {
                    emit_changed(&st, removed > 0);
                    let mut v = status_payload(&st);
                    v["removed_skills"] = json!(removed);
                    v
                }
                Err(e) => {
                    set_last_error(Some(e.clone()));
                    err_json(e)
                }
            }
        }
        _ => err_json("Unknown vault-sync action."),
    }
}

fn sleep_interruptible(total_secs: u64) -> bool {
    let mut waited = 0u64;
    while waited < total_secs {
        if agents::shutting() {
            return false;
        }
        let step = (total_secs - waited).min(5);
        thread::sleep(Duration::from_secs(step));
        waited += step;
    }
    !agents::shutting()
}

/// Start the silent background auto-updater for the installed Fridae Vault.
pub fn start_watcher() {
    if WATCHER_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    thread::spawn(|| {
        if !sleep_interruptible(STARTUP_CHECK_DELAY_SECS) {
            return;
        }
        loop {
            let know = knowledge_dir();
            if !agents::shutting()
                && let Ok(_guard) = OP_LOCK.try_lock()
            {
                let st = load_state(&know);
                if crate::extensions::job("vault", "vault-sync") && st.installed && st.auto_update && let Ok(checked) = check_updates_in(&know) {
                    let needs_update = checked.installed_sha.as_deref() != checked.latest_sha.as_deref();
                    if needs_update && let Some(latest_sha) = checked.latest_sha.clone() {
                        let _busy = BusyGuard::acquire();
                        match install_or_update_in(&know, None, None, false, Some((latest_sha, checked.etag.clone()))) {
                            Ok((updated, report)) => {
                                set_last_error(None);
                                drop(_busy);
                                emit_changed(&updated, report.written_files > 0 || report.removed_files > 0);
                            }
                            Err(e) => {
                                set_last_error(Some(e));
                                drop(_busy);
                            }
                        }
                    }
                }
            }
            if !sleep_interruptible(AUTO_CHECK_INTERVAL_SECS) {
                break;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;

    fn make_zip(path: &Path, entries: &[(&str, &[u8])], include_manifest: bool) {
        let f = fs::File::create(path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts = SimpleFileOptions::default();
        let mut manifest_files = BTreeMap::new();
        for (name, data) in entries {
            zw.start_file(format!("fridae-vault-main/{name}"), opts).unwrap();
            zw.write_all(data).unwrap();
            if let Some(rel) = name.strip_prefix("vault/") {
                manifest_files.insert(rel.to_string(), json!({"sha256": sha256_hex(data), "size": data.len()}));
            }
        }
        if include_manifest {
            let m = serde_json::to_vec(&json!({"schema_version": 1, "files": manifest_files})).unwrap();
            zw.start_file("fridae-vault-main/vault-manifest.json", opts).unwrap();
            zw.write_all(&m).unwrap();
        }
        zw.finish().unwrap();
    }

    #[test]
    fn validates_repo_branch_and_github_urls() {
        assert_eq!(validate_repo("aprilfridae/fridae-vault").unwrap(), "aprilfridae/fridae-vault");
        assert!(validate_repo("../evil/repo").is_err());
        assert!(validate_repo("justone").is_err());
        assert!(validate_branch("main").is_ok());
        assert!(validate_branch("-rf").is_err());
        assert!(validate_github_url("https://codeload.github.com/aprilfridae/fridae-vault/zip/main").is_ok());
        assert!(validate_github_url("https://evil.example.com/vault.zip").is_err());
        assert!(validate_github_url("http://github.com/aprilfridae/fridae-vault").is_err());
    }

    #[test]
    fn install_update_prune_and_uninstall_preserve_user_skills_and_notes() {
        let dir = paths::test_dir("vault-sync-lifecycle");
        fs::create_dir_all(&dir).unwrap();
        let know = dir.join("Knowledge");
        fs::create_dir_all(know.join("UI and UX/Skills/my-custom")).unwrap();
        fs::write(know.join("About you.md"), "Private user profile").unwrap();
        fs::write(know.join("House rules.md"), "Private rules").unwrap();
        fs::write(know.join("UI and UX/Skills/my-custom/SKILL.md"), "# User owned skill").unwrap();

        // v1 archive includes a skill colliding with user's `my-custom` + two vault skills
        let z1 = dir.join("v1.zip");
        make_zip(
            &z1,
            &[
                ("vault/UI and UX/Skills/my-custom/SKILL.md", b"# Vault overwrite attempt"),
                ("vault/UI and UX/Skills/unslop/SKILL.md", b"# Unslop v1"),
                ("vault/Coding workflow/Skills/tdd/SKILL.md", b"# TDD v1"),
                ("vault/Coding workflow/Skills/tdd/notes.md", b"Old extra"),
            ],
            true,
        );
        let (st1, rep1) = apply_archive_in(&know, &z1, DEFAULT_REPO, DEFAULT_BRANCH, "aaaa111", false).unwrap();
        assert!(st1.installed);
        assert!(st1.auto_update);
        assert_eq!(rep1.skill_count, 2);
        assert_eq!(rep1.skipped_user_skills, vec!["UI and UX/Skills/my-custom"]);
        assert_eq!(fs::read_to_string(know.join("UI and UX/Skills/my-custom/SKILL.md")).unwrap(), "# User owned skill");
        assert_eq!(fs::read_to_string(know.join("UI and UX/Skills/unslop/SKILL.md")).unwrap(), "# Unslop v1");
        assert!(know.join("UI and UX/Skills/unslop").join(MANAGED_MARKER).is_file());

        // v2 archive updates unslop, removes tdd/notes.md, removes tdd entirely, adds a new skill
        let z2 = dir.join("v2.zip");
        make_zip(
            &z2,
            &[
                ("vault/UI and UX/Skills/unslop/SKILL.md", b"# Unslop v2"),
                ("vault/Writing/Skills/ux-copy/SKILL.md", b"# UX Copy v2"),
            ],
            true,
        );
        let (st2, rep2) = apply_archive_in(&know, &z2, DEFAULT_REPO, DEFAULT_BRANCH, "bbbb222", false).unwrap();
        assert_eq!(st2.installed_sha.as_deref(), Some("bbbb222"));
        assert_eq!(rep2.skill_count, 2);
        assert_eq!(rep2.removed_files, 2);
        assert_eq!(fs::read_to_string(know.join("UI and UX/Skills/unslop/SKILL.md")).unwrap(), "# Unslop v2");
        assert!(!know.join("Coding workflow/Skills/tdd").exists());
        assert_eq!(fs::read_to_string(know.join("Writing/Skills/ux-copy/SKILL.md")).unwrap(), "# UX Copy v2");

        // Uninstall removes ONLY managed vault skills, never user skills or personal notes
        let (st3, removed) = uninstall_in(&know).unwrap();
        assert!(!st3.installed);
        assert!(!st3.auto_update);
        assert_eq!(removed, 2);
        assert!(!know.join("UI and UX/Skills/unslop").exists());
        assert!(!know.join("Writing/Skills/ux-copy").exists());
        assert_eq!(fs::read_to_string(know.join("UI and UX/Skills/my-custom/SKILL.md")).unwrap(), "# User owned skill");
        assert_eq!(fs::read_to_string(know.join("About you.md")).unwrap(), "Private user profile");
        assert_eq!(fs::read_to_string(know.join("House rules.md")).unwrap(), "Private rules");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_checksum_mismatch_and_traversal() {
        let dir = paths::test_dir("vault-sync-sec");
        fs::create_dir_all(&dir).unwrap();
        let know = dir.join("Knowledge");

        // Tampered manifest checksum must fail
        let bad_sha = dir.join("bad-sha.zip");
        {
            let f = fs::File::create(&bad_sha).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = SimpleFileOptions::default();
            zw.start_file("fridae-vault-main/vault/UI and UX/Skills/test/SKILL.md", opts).unwrap();
            zw.write_all(b"real content").unwrap();
            let m = serde_json::to_vec(&json!({
                "schema_version": 1,
                "files": { "UI and UX/Skills/test/SKILL.md": { "sha256": "0000000000000000000000000000000000000000000000000000000000000000", "size": 12 } }
            })).unwrap();
            zw.start_file("fridae-vault-main/vault-manifest.json", opts).unwrap();
            zw.write_all(&m).unwrap();
            zw.finish().unwrap();
        }
        assert!(apply_archive_in(&know, &bad_sha, DEFAULT_REPO, DEFAULT_BRANCH, "cccc333", false).is_err());

        // Path traversal entry must fail
        let bad_zip = dir.join("traversal.zip");
        {
            let f = fs::File::create(&bad_zip).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = SimpleFileOptions::default();
            zw.start_file("../escape.txt", opts).unwrap();
            zw.write_all(b"evil").unwrap();
            zw.finish().unwrap();
        }
        assert!(apply_archive_in(&know, &bad_zip, DEFAULT_REPO, DEFAULT_BRANCH, "dddd444", false).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
