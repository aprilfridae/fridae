//! User themes and custom CSS for desktop ricing (`~/.config/fridae` on Linux/macOS, `%APPDATA%\Fridae` on Windows).
//!
//! Supports:
//! - Live-reloaded `theme.css` (ideal target for matugen, wallust, pywal, Stylix, or dotfiles symlinks)
//! - Live-reloaded `custom.css` (arbitrary CSS overrides applied after `theme.css`)
//! - Drop-in selectable themes in `themes/*.css` (auto-discovered in Settings -> Appearance)
//! - Window-level preferences in `appearance.json` (`transparent` WebView, `frameless_linux` for tiling WMs)
//! - Instant reload on file save or Unix `SIGUSR2` (`pkill -i -USR2 fridae`)

use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, UNIX_EPOCH},
};

use serde_json::{Value, json};

use crate::{agents::BUS, paths};

/// Maximum bytes read from any single user stylesheet (guards against accidentally symlinking a huge file).
const MAX_CSS_BYTES: u64 = 256 * 1024;

static FORCE_RELOAD: AtomicBool = AtomicBool::new(false);
static SAVE_LOCK: Mutex<()> = Mutex::new(());

pub const TEMPLATE_CSS: &str = r#"/* Fridae user theme (live-reloaded on save, or via `pkill -i -USR2 fridae`).
 *
 * Point matugen, wallust, pywal, Stylix, or your dotfiles symlink right at this file.
 * Any `.css` file dropped into the `themes/` folder beside this file also appears in
 * Settings -> Appearance automatically (optional first-line title: `@name: My Theme`).
 *
 * Uncomment only the tokens you want to override — everything else inherits cleanly
 * from your active built-in theme.
 */

:root {
  /* Core surfaces (use rgba(...) with Window Transparency enabled for Hyprland/niri blur) */
  /* --bg: #11111b; */
  /* --panel: #181825; */
  /* --raised: #1e1e2e; */
  /* --card: #181825; */
  /* --muted-bg: #1e1e2e; */
  /* --side-bg: #11111b; */
  /* --msg-bg: #1e1e2e; */
  /* --code-bg: #181825; */

  /* Text */
  /* --text: #cdd6f4; */
  /* --ink: #11111b; */ /* inverse text on --text fills */
  /* --dim: #a6adc8; */
  /* --quiet: #9399b2; */
  /* --faint: #6c7086; */
  /* --msg-ink: #cdd6f4; */

  /* Sidebar */
  /* --side-ink: #cdd6f4; */
  /* --side-dim: #a6adc8; */
  /* --side-line: rgba(205, 214, 244, 0.08); */
  /* --side-hover: rgba(205, 214, 244, 0.06); */
  /* --side-on: rgba(205, 214, 244, 0.12); */

  /* Interactive states */
  /* --hover: rgba(205, 214, 244, 0.06); */
  /* --press: rgba(205, 214, 244, 0.12); */
  /* --ctl-hover: rgba(205, 214, 244, 0.08); */

  /* Accent & primary action */
  /* --accent: #cba6f7; */
  /* --main: #cba6f7; */
  /* --main-hover: #b4befe; */
  /* --main-ink: #11111b; */
  /* --focus: color-mix(in srgb, var(--accent) 80%, transparent); */

  /* Status & semantic alerts */
  /* --warn: #f9e2af; */
  /* --warn-ink: #11111b; */
  /* --warn-bg: rgba(249, 226, 175, 0.14); */
  /* --bad: #f38ba8; */
  /* --bad-ink: #11111b; */
  /* --bad-bg: rgba(243, 139, 168, 0.14); */

  /* Syntax highlighting (keyword, string, comment, number, function, type) */
  /* --hl-k: #cba6f7; */
  /* --hl-s: #a6e3a1; */
  /* --hl-c: #6c7086; */
  /* --hl-n: #fab387; */
  /* --hl-f: #89b4fa; */
  /* --hl-t: #f9e2af; */

  /* Borders & top-bar/drawer outline */
  /* --line: rgba(205, 214, 244, 0.10); */
  /* --line-strong: rgba(205, 214, 244, 0.18); */
  /* --fold-line: color-mix(in oklab, var(--text) 22%, var(--bg)); */

  /* Frosted glass */
  /* --glass-opacity: 76%; */
  /* --glass-blur: 16px; */
  /* --glass-saturation: 1.1; */

  /* Radii (set to 0px for sharp tiling-WM rices) */
  /* --r-s: 6px; */
  /* --r-m: 10px; */
  /* --r-l: 14px; */

  /* Typography */
  /* --sans: "Inter", system-ui, sans-serif; */
  /* --mono: "JetBrains Mono", ui-monospace, monospace; */
}
"#;

pub const CUSTOM_TEMPLATE_CSS: &str = r#"/* Fridae custom CSS (live-reloaded on save, applied after theme.css).
 * Put any extra layout or component tweaks here.
 */
"#;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Prefs {
    pub transparent: bool,
    pub frameless_linux: bool,
    pub active_user_theme: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserThemeEntry {
    pub id: String,
    pub name: String,
    pub file: String,
}

/// User-facing config folder (`~/.config/fridae` on Linux/macOS, `%APPDATA%\Fridae` on Windows).
/// Honors `FRIDAE_CONFIG_DIR` when set.
pub fn config_dir() -> PathBuf {
    #[cfg(test)]
    {
        paths::test_dir("user-theme")
    }
    #[cfg(not(test))]
    {
        if let Ok(over) = env::var("FRIDAE_CONFIG_DIR")
            && !over.trim().is_empty()
        {
            return PathBuf::from(over);
        }
        #[cfg(windows)]
        {
            if let Ok(appdata) = env::var("APPDATA")
                && !appdata.trim().is_empty()
            {
                return PathBuf::from(appdata).join("Fridae");
            }
            paths::home_dir().join("AppData").join("Roaming").join("Fridae")
        }
        #[cfg(target_os = "linux")]
        {
            if let Ok(xdg) = env::var("XDG_CONFIG_HOME")
                && !xdg.trim().is_empty()
            {
                return PathBuf::from(xdg).join("fridae");
            }
            paths::home_dir().join(".config").join("fridae")
        }
        #[cfg(target_os = "macos")]
        {
            paths::home_dir().join(".config").join("fridae")
        }
    }
}

/// Whether the current session looks like a Linux tiling WM (Hyprland, niri, Sway, i3, etc.).
pub fn is_tiling_wm() -> bool {
    if env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
        || env::var_os("NIRI_SOCKET").is_some()
        || env::var_os("SWAYSOCK").is_some()
        || env::var_os("I3SOCK").is_some()
    {
        return true;
    }
    if let Ok(desk) = env::var("XDG_CURRENT_DESKTOP") {
        let lower = desk.to_ascii_lowercase();
        for wm in ["hyprland", "niri", "sway", "i3", "river", "bspwm", "dwm", "awesome", "qtile"] {
            if lower.contains(wm) {
                return true;
            }
        }
    }
    false
}

fn env_flag(name: &str) -> bool {
    env::var(name).is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

pub fn load_file_prefs_in(dir: &Path) -> Prefs {
    let mut p = Prefs::default();
    if let Ok(raw) = fs::read_to_string(dir.join("appearance.json"))
        && let Ok(v) = serde_json::from_str::<Value>(&raw)
    {
        p.transparent = v["transparent"].as_bool().unwrap_or(false);
        p.frameless_linux = v["frameless_linux"].as_bool().unwrap_or(false);
        p.active_user_theme = sanitize_slug(v["active_user_theme"].as_str().unwrap_or(""));
    }
    p
}

pub fn load_prefs() -> Prefs {
    load_prefs_in(&config_dir())
}

pub fn load_prefs_in(dir: &Path) -> Prefs {
    let mut p = load_file_prefs_in(dir);
    if env_flag("FRIDAE_TRANSPARENT") {
        p.transparent = true;
    }
    if env_flag("FRIDAE_NO_CSD") {
        p.frameless_linux = true;
    }
    p
}

fn write_prefs_in(dir: &Path, prefs: &Prefs) -> Result<(), String> {
    let body = json!({
        "transparent": prefs.transparent,
        "frameless_linux": prefs.frameless_linux,
        "active_user_theme": sanitize_slug(&prefs.active_user_theme),
    });
    let text = serde_json::to_string_pretty(&body).unwrap_or_default() + "\n";
    let dst = dir.join("appearance.json");
    paths::write_atomic_file(&dst, text.as_bytes(), false).map_err(|e| format!("Could not save {}: {e}", dst.display()))
}

#[cfg(test)]
pub fn save_prefs_in(dir: &Path, prefs: &Prefs) -> Result<(), String> {
    let _guard = SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    write_prefs_in(dir, prefs)
}

fn sanitize_slug(raw: &str) -> String {
    let trimmed = raw.trim().strip_prefix("user:").unwrap_or(raw.trim());
    let clean: String = trimmed
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(64)
        .collect();
    clean
}

fn title_case(slug: &str) -> String {
    slug.split(['-', '_'])
        .filter(|s| !s.is_empty())
        .map(|part| {
            let mut cs = part.chars();
            match cs.next() {
                Some(first) => first.to_uppercase().collect::<String>() + cs.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse_header_name(css: &str) -> Option<String> {
    for line in css.lines().take(6) {
        if let Some(pos) = line.find("@name:") {
            let rest = &line[pos + 6..];
            let name = rest.split("*/").next().unwrap_or(rest).trim();
            if !name.is_empty() && name.len() <= 48 {
                return Some(name.to_string());
            }
        }
    }
    None
}

fn read_css_capped(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_CSS_BYTES {
        return None;
    }
    fs::read_to_string(path).ok()
}

pub fn list_themes_in(dir: &Path) -> Vec<UserThemeEntry> {
    let themes_dir = dir.join("themes");
    let Ok(entries) = fs::read_dir(&themes_dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("css"))
            && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
        {
            let slug = sanitize_slug(stem);
            if slug.is_empty() || slug != stem {
                continue;
            }
            let Some(css) = read_css_capped(&path) else {
                continue;
            };
            let name = parse_header_name(&css).unwrap_or_else(|| title_case(&slug));
            out.push(UserThemeEntry {
                id: slug,
                name,
                file: path.to_string_lossy().into_owned(),
            });
        }
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

pub fn compose_css_in(dir: &Path, active_slug: &str) -> (String, String, bool, bool) {
    let mut theme_parts = Vec::new();
    let slug = sanitize_slug(active_slug);
    if !slug.is_empty()
        && let Some(entry) = list_themes_in(dir).into_iter().find(|t| t.id == slug)
        && let Some(sel) = read_css_capped(Path::new(&entry.file))
    {
        theme_parts.push(sel);
    }
    let theme_file = dir.join("theme.css");
    let has_theme = theme_file.is_file();
    if let Some(t) = read_css_capped(&theme_file) {
        theme_parts.push(t);
    }
    let custom_file = dir.join("custom.css");
    let has_custom = custom_file.is_file();
    let custom_css = read_css_capped(&custom_file).unwrap_or_default();
    (theme_parts.join("\n\n"), custom_css, has_theme, has_custom)
}

/// Create `config_dir()`, `themes/`, and starter `theme.css` / `custom.css` without overwriting existing files
/// (including dangling dotfiles symlinks).
pub fn init_templates_in(dir: &Path) -> Result<bool, String> {
    fs::create_dir_all(dir.join("themes")).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    let mut created = false;
    let theme_path = dir.join("theme.css");
    if fs::symlink_metadata(&theme_path).is_err() {
        fs::write(&theme_path, TEMPLATE_CSS).map_err(|e| format!("Could not write {}: {e}", theme_path.display()))?;
        created = true;
    }
    let custom_path = dir.join("custom.css");
    if fs::symlink_metadata(&custom_path).is_err() {
        fs::write(&custom_path, CUSTOM_TEMPLATE_CSS)
            .map_err(|e| format!("Could not write {}: {e}", custom_path.display()))?;
        created = true;
    }
    Ok(created)
}

pub fn snapshot_in(dir: &Path) -> Value {
    let prefs = load_prefs_in(dir);
    let themes = list_themes_in(dir);
    let active = if themes.iter().any(|t| t.id == prefs.active_user_theme) {
        prefs.active_user_theme.clone()
    } else {
        String::new()
    };
    let (theme_css, custom_css, has_theme_css, has_custom_css) = compose_css_in(dir, &active);
    json!({
        "ok": true,
        "dir": dir.to_string_lossy(),
        "themes": themes.iter().map(|t| json!({ "id": t.id, "name": t.name, "file": t.file })).collect::<Vec<_>>(),
        "active": active,
        "theme_css": theme_css,
        "custom_css": custom_css,
        "has_theme_css": has_theme_css,
        "has_custom_css": has_custom_css,
        "transparent": prefs.transparent,
        "frameless_linux": prefs.frameless_linux,
        "transparent_env": env_flag("FRIDAE_TRANSPARENT"),
        "frameless_linux_env": env_flag("FRIDAE_NO_CSD"),
        "tiling_wm": is_tiling_wm(),
        "is_linux": cfg!(target_os = "linux"),
        "template": TEMPLATE_CSS,
    })
}

pub fn snapshot() -> Value {
    snapshot_in(&config_dir())
}

pub fn emit_reload() {
    BUS.put("user_css", snapshot());
}

fn apply_set_in(dir: &Path, body: &Value) -> Result<Prefs, String> {
    let _guard = SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut prefs = load_file_prefs_in(dir);
    if let Some(a) = body.get("active").and_then(Value::as_str) {
        prefs.active_user_theme = sanitize_slug(a);
    }
    if let Some(t) = body.get("transparent").and_then(Value::as_bool) {
        prefs.transparent = t;
    }
    if let Some(f) = body.get("frameless_linux").and_then(Value::as_bool) {
        prefs.frameless_linux = f;
    }
    write_prefs_in(dir, &prefs)?;
    Ok(prefs)
}

pub fn handle_post(body: &Value) -> Value {
    let dir = config_dir();
    match body["action"].as_str().unwrap_or("") {
        "set" => {
            if let Err(e) = apply_set_in(&dir, body) {
                return json!({ "ok": false, "error": e });
            }
            emit_reload();
            snapshot_in(&dir)
        }
        "init" => {
            if let Err(e) = init_templates_in(&dir) {
                return json!({ "ok": false, "error": e });
            }
            if body["open"].as_bool().unwrap_or(false) {
                let _ = paths::open_that(&dir);
            }
            emit_reload();
            snapshot_in(&dir)
        }
        "open" => {
            if let Err(e) = fs::create_dir_all(&dir) {
                return json!({ "ok": false, "error": format!("Could not create {}: {e}", dir.display()) });
            }
            let _ = paths::open_that(&dir);
            snapshot_in(&dir)
        }
        "reload" => {
            emit_reload();
            snapshot_in(&dir)
        }
        other => json!({ "ok": false, "error": format!("Unknown user-theme action: {other}") }),
    }
}

fn file_sig(path: &Path) -> (u128, u64) {
    let Ok(m) = fs::metadata(path) else { return (0, 0); };
    let mt = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    (mt, m.len())
}

fn dir_fingerprint(dir: &Path) -> Vec<(String, u128, u64)> {
    let mut sig = Vec::new();
    for name in ["theme.css", "custom.css", "appearance.json"] {
        let (mt, len) = file_sig(&dir.join(name));
        sig.push((name.to_string(), mt, len));
    }
    if let Ok(entries) = fs::read_dir(dir.join("themes")) {
        let mut tfiles: Vec<_> = entries
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                if p.extension().and_then(|x| x.to_str()).is_some_and(|x| x.eq_ignore_ascii_case("css")) {
                    let (mt, len) = file_sig(&p);
                    Some((format!("themes/{}", e.file_name().to_string_lossy()), mt, len))
                } else {
                    None
                }
            })
            .collect();
        tfiles.sort();
        sig.extend(tfiles);
    }
    sig
}

#[cfg(unix)]
extern "C" fn on_sigusr2(_sig: libc::c_int) {
    FORCE_RELOAD.store(true, Ordering::Relaxed);
}

/// Start the lightweight live-reload watcher for `config_dir()` (plus `SIGUSR2` on Unix).
pub fn start_watcher() {
    #[cfg(unix)]
    unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = on_sigusr2 as *const () as libc::sighandler_t;
        sa.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut sa.sa_mask);
        libc::sigaction(libc::SIGUSR2, &sa, std::ptr::null_mut());
    }
    let _ = thread::Builder::new().name("user-theme-watch".into()).spawn(|| {
        let dir = config_dir();
        let mut last = dir_fingerprint(&dir);
        let mut notify: Option<crate::store_util::DirNotify> = None;
        let mut themes_watched = false;
        while !crate::agents::shutting() {
            if notify.is_none() && dir.is_dir() {
                notify = crate::store_util::DirNotify::new().filter(|n| n.add_dir(&dir));
                themes_watched = false;
            }
            if let Some(n) = &notify && !themes_watched && dir.join("themes").is_dir() {
                themes_watched = n.add_dir(&dir.join("themes"));
            }
            let woke = match &notify {
                Some(n) => n.wait(Duration::from_secs(3)),
                None => {
                    thread::sleep(Duration::from_secs(if dir.is_dir() { 2 } else { 5 }));
                    true
                }
            };
            if crate::agents::shutting() {
                break;
            }
            let forced = FORCE_RELOAD.swap(false, Ordering::Relaxed);
            if !forced && !woke {
                continue;
            }
            let now = dir_fingerprint(&dir);
            if forced || now != last {
                last = now;
                emit_reload();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh_dir(tag: &str) -> PathBuf {
        let d = paths::test_dir(&format!("user-theme-{tag}"));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn lists_and_names_drop_in_themes() {
        let d = fresh_dir("list");
        fs::create_dir_all(d.join("themes")).unwrap();
        fs::write(d.join("themes/catppuccin-mocha.css"), "/* @name: Catppuccin Mocha */\n:root { --bg: #1e1e2e; }").unwrap();
        fs::write(d.join("themes/gruvbox_dark.css"), ":root { --bg: #282828; }").unwrap();
        fs::write(d.join("themes/ignore.txt"), "not css").unwrap();
        let list = list_themes_in(&d);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, "catppuccin-mocha");
        assert_eq!(list[0].name, "Catppuccin Mocha");
        assert_eq!(list[1].id, "gruvbox_dark");
        assert_eq!(list[1].name, "Gruvbox Dark");
    }

    #[test]
    fn composes_selected_then_theme_then_custom_and_blocks_traversal() {
        let d = fresh_dir("compose");
        fs::create_dir_all(d.join("themes")).unwrap();
        fs::write(d.join("themes/nord.css"), ":root { --accent: #88c0d0; }").unwrap();
        fs::write(d.join("theme.css"), ":root { --bg: #2e3440; }").unwrap();
        fs::write(d.join("custom.css"), ".side { border: 0; }").unwrap();

        let (theme_css, custom_css, has_t, has_c) = compose_css_in(&d, "nord");
        assert!(has_t && has_c);
        assert!(theme_css.contains("#88c0d0"));
        assert!(theme_css.contains("#2e3440"));
        assert!(theme_css.find("#88c0d0").unwrap() < theme_css.find("#2e3440").unwrap());
        assert_eq!(custom_css, ".side { border: 0; }");

        // Path traversal in slug must be sanitized away
        assert_eq!(sanitize_slug("../../etc/passwd"), "etcpasswd");
    }

    #[test]
    fn init_templates_is_non_destructive() {
        let d = fresh_dir("init");
        fs::write(d.join("theme.css"), "/* user custom */").unwrap();
        assert!(init_templates_in(&d).unwrap());
        assert_eq!(fs::read_to_string(d.join("theme.css")).unwrap(), "/* user custom */");
        assert!(d.join("custom.css").is_file());
        assert!(d.join("themes").is_dir());
    }

    #[test]
    fn prefs_round_trip_and_fingerprint_detects_edits() {
        let d = fresh_dir("prefs");
        let before = dir_fingerprint(&d);
        let p = Prefs { transparent: true, frameless_linux: true, active_user_theme: "rose-pine".into() };
        save_prefs_in(&d, &p).unwrap();
        assert_eq!(load_prefs_in(&d), p);
        assert_ne!(dir_fingerprint(&d), before);
    }

    #[test]
    fn template_css_has_no_nested_comments_and_documents_reload() {
        // Ensure no `/*` appears inside an already-open `/* ... */` comment block.
        let mut rest = TEMPLATE_CSS;
        while let Some(open) = rest.find("/*") {
            let after_open = &rest[open + 2..];
            let close = after_open.find("*/").expect("unclosed CSS comment in TEMPLATE_CSS");
            let inner = &after_open[..close];
            assert!(!inner.contains("/*"), "nested CSS comment in TEMPLATE_CSS: {inner}");
            rest = &after_open[close + 2..];
        }
        assert!(TEMPLATE_CSS.contains("pkill -i -USR2 fridae"));
        assert!(TEMPLATE_CSS.contains("--hl-k:"));
        assert!(TEMPLATE_CSS.contains("--side-ink:"));
    }

    #[test]
    fn uppercase_css_extension_resolves_in_compose_and_list() {
        let d = fresh_dir("upper-css");
        fs::create_dir_all(d.join("themes")).unwrap();
        fs::write(d.join("themes/tokyo-night.CSS"), "/* @name: Tokyo Night */\n:root { --accent: #7aa2f7; }").unwrap();
        let list = list_themes_in(&d);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "tokyo-night");
        assert_eq!(list[0].name, "Tokyo Night");
        let (theme_css, _, _, _) = compose_css_in(&d, "tokyo-night");
        assert!(theme_css.contains("#7aa2f7"));
    }

    #[cfg(unix)]
    #[test]
    fn init_templates_preserves_dangling_symlinks() {
        use std::os::unix::fs::symlink;
        let d = fresh_dir("dangling-symlink");
        let target = d.join("does-not-exist-yet.css");
        symlink(&target, d.join("theme.css")).unwrap();
        assert!(init_templates_in(&d).unwrap());
        assert!(fs::symlink_metadata(d.join("theme.css")).unwrap().file_type().is_symlink());
        assert!(!target.exists());
        assert!(d.join("custom.css").is_file());
    }

    #[test]
    fn env_overrides_do_not_persist_into_appearance_json() {
        struct EnvGuard;
        impl Drop for EnvGuard {
            fn drop(&mut self) {
                unsafe {
                    env::remove_var("FRIDAE_TRANSPARENT");
                    env::remove_var("FRIDAE_NO_CSD");
                }
            }
        }
        let d = fresh_dir("env-non-persist");
        let _guard = EnvGuard;
        unsafe {
            env::set_var("FRIDAE_TRANSPARENT", "1");
            env::set_var("FRIDAE_NO_CSD", "1");
        }
        // Effective prefs see the env overrides
        let eff = load_prefs_in(&d);
        assert!(eff.transparent);
        assert!(eff.frameless_linux);
        // Updating only `active` must not persist env-overridden booleans to disk
        apply_set_in(&d, &json!({ "active": "nord" })).unwrap();
        let on_disk = load_file_prefs_in(&d);
        assert!(!on_disk.transparent);
        assert!(!on_disk.frameless_linux);
        assert_eq!(on_disk.active_user_theme, "nord");
    }
}
