//! Installing a downloaded update, with a small splash window instead of console windows.
//!
//! The old app starts the NEW program from the download folder as
//!   `Fridae.exe --apply-update <old pid> <install folder> <version> [relaunch]` (`Fridae` in the Linux folder)
//! and exits. The new program waits for the old one to close, copies its own folder over the install folder
//! while a progress bar fills, opens the installed app and quits. Nothing here runs a console program, so no
//! console window can appear. It uses nothing from `paths`, which would point at the download folder here.

use crate::paths::Start;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::WindowBuilder,
};
use wry::{WebContext, WebViewBuilder};

/// The program's name (`Fridae.exe`, or `Fridae` in the Linux folder), and its name before the rename
/// (`paths::OLD_EXE_NAME`): an install folder may still hold only that one. Constants only: nothing in `paths` that
/// would point at the download folder.
use crate::paths::{EXE_NAME, OLD_EXE_NAME};

/// Whether `folder` holds the app's program, under its new or its old name.
fn has_program(folder: &Path) -> bool {
    folder.join(EXE_NAME).is_file() || folder.join(OLD_EXE_NAME).is_file()
}

enum Msg {
    Progress(f64, String),
    Close,
}

/// Wait (up to `secs`) for a process to exit. No process (0, or a number too big to be one) is not waited for: to
/// the system 0 means every process of this one's group, which is always there.
#[cfg(not(windows))]
fn wait_for_exit(pid: u32, secs: u32) {
    let Ok(pid) = libc::pid_t::try_from(pid) else { return };
    if pid <= 0 {
        return;
    }
    for _ in 0..secs * 4 {
        // SAFETY: signal 0 only asks whether the process is there; nothing is sent
        let alive = unsafe { libc::kill(pid, 0) == 0 } || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM);
        if !alive {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}


#[cfg(windows)]
fn wait_for_exit(pid: u32, secs: u32) {
    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
        fn WaitForSingleObject(handle: isize, ms: u32) -> u32;
        fn CloseHandle(handle: isize) -> i32;
    }
    const SYNCHRONIZE: u32 = 0x0010_0000;
    unsafe {
        let h = OpenProcess(SYNCHRONIZE, 0, pid);
        if h != 0 {
            WaitForSingleObject(h, secs * 1000);
            CloseHandle(h);
        }
    }
}

/// Every file under `dir`. A link to a file counts as that file only when the file is inside `dir` too (one leading
/// anywhere else would copy that file into the install folder); a link to a folder is never followed (it could lead
/// anywhere, or round in a circle).
fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(root) = dir.canonicalize() else { return };
    files_below(dir, &root, out);
}

fn files_below(dir: &Path, root: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = entry.path();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            files_below(&p, root, out);
        } else if kind.is_file() || (kind.is_symlink() && p.is_file() && p.canonicalize().is_ok_and(|real| real.starts_with(root))) {
            out.push(p);
        }
    }
}

/// Whether two folders are the same one, however they are written: the update must never copy a folder onto itself
/// (each file would be cut to nothing before it is read).
fn same_folder(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y)
}

/// Copy a file, retrying for a few seconds while the old app's files are still being let go.
fn copy_with_retry(from: &Path, to: &Path) -> bool {
    if let Some(parent) = to.parent() {
        let _ = fs::create_dir_all(parent);
    }
    for _ in 0..40 {
        if fs::copy(from, to).is_ok() {
            return true;
        }
        thread::sleep(Duration::from_millis(250));
    }
    false
}

/// Folders older versions shipped inside `_internal` that the new version no longer has: the old `skills`, `guides`
/// and `team` folders (moved into `_internal/vault`), and the knowledge categories older versions bundled beside
/// `vault/Fridae` (the maintainer's own vault, which no longer ships: Knowledge starts empty). Path logic only: every
/// path is inside `target/_internal`, and a folder the new version still ships is never listed.
const STALE: [&str; 6] = ["skills", "guides", "team", "vault/Roblox", "vault/UI and UX", "vault/Coding workflow"];

fn stale_folders(source: &Path, target: &Path, source_has: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    if same_folder(source, target) {
        return Vec::new();
    }
    STALE
        .iter()
        .filter(|name| !source_has(&source.join("_internal").join(name)))
        .map(|name| target.join("_internal").join(name))
        .collect()
}

/// Remove the stale folders, only inside the app's own install folder (the one holding the app's program).
fn remove_stale(source: &Path, target: &Path) {
    if !has_program(target) {
        return;
    }
    for dir in stale_folders(source, target, |p| p.is_dir()) {
        let is_real_dir = fs::symlink_metadata(&dir).map(|m| m.is_dir()).unwrap_or(false);
        if is_real_dir && dir.starts_with(target) {
            let _ = fs::remove_dir_all(&dir);
        }
    }
}

fn is_mac_app_bundle(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("app"))
}

/// Resolve the staged `.app` root from the running installer binary (`.../Fridae.app/Contents/MacOS/Fridae` -> `.../Fridae.app`).
fn mac_app_root(exe_parent: &Path) -> Option<PathBuf> {
    if is_mac_app_bundle(exe_parent) {
        return Some(exe_parent.to_path_buf());
    }
    let contents = exe_parent.parent()?;
    if contents.file_name().and_then(|n| n.to_str()) != Some("Contents") {
        return None;
    }
    let app = contents.parent()?;
    is_mac_app_bundle(app).then(|| app.to_path_buf())
}

/// Atomically replace an installed macOS `.app` bundle, preserving symlinks and code signature, with rollback on failure.
fn install_mac_app(source_app: &Path, target_app: &Path, pid: u32, report: impl Fn(f64, &str)) -> bool {
    report(0.0, "Waiting for Fridae to close");
    wait_for_exit(pid, 60);
    if same_folder(source_app, target_app) {
        return false;
    }
    let Some(parent) = target_app.parent() else { return false };
    let Some(name) = target_app.file_name().and_then(|n| n.to_str()) else { return false };
    let staged_new = parent.join(format!(".{name}.new"));
    let backup_prev = parent.join(format!(".{name}.prev"));
    let _ = fs::remove_dir_all(&staged_new);
    let _ = fs::remove_dir_all(&backup_prev);

    report(0.25, "Copying Fridae.app");
    // On macOS, /usr/bin/ditto preserves resource forks, symlinks, xattrs, and code signatures cleanly.
    let copied = if cfg!(target_os = "macos") && Path::new("/usr/bin/ditto").is_file() {
        Command::new("/usr/bin/ditto")
            .arg(source_app)
            .arg(&staged_new)
            .start()
            .and_then(|mut c| c.wait())
            .is_ok_and(|s| s.success())
    } else {
        copy_tree_preserving(source_app, &staged_new)
    };
    if !copied || !staged_new.join("Contents").join("MacOS").join(EXE_NAME).is_file() {
        let _ = fs::remove_dir_all(&staged_new);
        return false;
    }

    report(0.85, "Swapping Fridae.app");
    let had_target = target_app.exists();
    if had_target && fs::rename(target_app, &backup_prev).is_err() {
        let _ = fs::remove_dir_all(&staged_new);
        return false;
    }
    if fs::rename(&staged_new, target_app).is_err() {
        if had_target {
            let _ = fs::rename(&backup_prev, target_app);
        }
        let _ = fs::remove_dir_all(&staged_new);
        return false;
    }
    let _ = fs::remove_dir_all(&backup_prev);
    report(1.0, "Installed");
    true
}

fn copy_tree_preserving(src: &Path, dst: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(src) else { return false };
    if meta.file_type().is_symlink() {
        #[cfg(unix)]
        {
            if let Ok(link) = fs::read_link(src) {
                if let Some(p) = dst.parent() {
                    let _ = fs::create_dir_all(p);
                }
                return std::os::unix::fs::symlink(link, dst).is_ok();
            }
        }
        return false;
    }
    if meta.is_dir() {
        if fs::create_dir_all(dst).is_err() {
            return false;
        }
        for entry in fs::read_dir(src).into_iter().flatten().flatten() {
            if !copy_tree_preserving(&entry.path(), &dst.join(entry.file_name())) {
                return false;
            }
        }
        return true;
    }
    if let Some(p) = dst.parent() {
        let _ = fs::create_dir_all(p);
    }
    fs::copy(src, dst).is_ok()
}

fn install(source: &Path, target: &Path, pid: u32, report: impl Fn(f64, &str)) -> bool {
    if is_mac_app_bundle(target)
        && let Some(src_app) = mac_app_root(source)
    {
        return install_mac_app(&src_app, target, pid, report);
    }
    report(0.0, "Waiting for Fridae to close");
    wait_for_exit(pid, 60);
    let mut files = Vec::new();
    files_under(source, &mut files);
    let total = files.len().max(1);
    let mut ok = true;
    for (i, f) in files.iter().enumerate() {
        let Ok(rel) = f.strip_prefix(source) else { continue };
        ok &= copy_with_retry(f, &target.join(rel));
        if i % 4 == 0 || i + 1 == total {
            report((i + 1) as f64 / total as f64, "Installing");
        }
    }
    if ok {
        remove_stale(source, target); // only once the new version is fully in place
    }
    ok
}

fn page(version: &str) -> String {
    use base64::Engine;
    let logo = base64::engine::general_purpose::STANDARD.encode(include_bytes!("../../ui/logo.png"));
    let version = version.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '.').collect::<String>();
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><style>
html,body{{margin:0;height:100%;background:#0c0c0d;color:#e8e8e8;font:13px "Segoe UI Variable Text","Segoe UI",system-ui,sans-serif;
  user-select:none;cursor:default;overflow:hidden}}
body{{display:flex;flex-direction:column;align-items:center;justify-content:center;gap:14px;box-sizing:border-box;
  border:1px solid #2a2a2c}}
img{{width:44px;height:44px;opacity:.95}}
h1{{margin:0;font-size:15px;font-weight:600;letter-spacing:.01em}}
.v{{color:#8a8a8f;font-size:12px;margin-top:-8px}}
.bar{{width:260px;height:4px;border-radius:2px;background:#1f1f22;overflow:hidden}}
.fill{{height:100%;width:0;background:#e8e8e8;border-radius:2px;transition:width .2s ease}}
.s{{color:#8a8a8f;font-size:12px;height:16px}}
</style></head><body>
<img src="data:image/png;base64,{logo}" alt="">
<h1>Updating Fridae</h1><div class="v">Version {version}</div>
<div class="bar"><div class="fill" id="f"></div></div><div class="s" id="s">Starting</div>
<script>function set(p,t){{document.getElementById('f').style.width=(p*100).toFixed(1)+'%';document.getElementById('s').textContent=t;}}</script>
</body></html>"#
    )
}

/// `--apply-update <pid> <install> <version> [relaunch] [--installed-marker <file> <sha>]`. Returns when the update is in place.
pub fn run(args: &[String]) {
    let pid: u32 = args.first().and_then(|v| v.parse().ok()).unwrap_or(0);
    let Some(target) = args.get(1).map(PathBuf::from) else { return };
    let version = args.get(2).cloned().unwrap_or_default();
    let relaunch = args.iter().any(|a| a == "relaunch");
    let marker = args
        .iter()
        .position(|a| a == "--installed-marker")
        .and_then(|i| Some((PathBuf::from(args.get(i + 1)?), args.get(i + 2)?.clone())))
        .filter(|(_, sha)| sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()));
    let Some(source) = crate::paths::current_exe().and_then(|e| e.parent().map(Path::to_path_buf)) else { return };
    if same_folder(&source, &target) || (is_mac_app_bundle(&target) && mac_app_root(&source).is_some_and(|s| same_folder(&s, &target))) {
        return;
    }

    let event_loop = EventLoopBuilder::<Msg>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let worker = {
        let (source, target, version, marker) = (source.clone(), target.clone(), version.clone(), marker.clone());
        move || {
            let p = proxy.clone();
            let ok = install(&source, &target, pid, |f, text| {
                let _ = p.send_event(Msg::Progress(f, text.to_string()));
            });
            if ok && let Some((marker_path, sha)) = &marker {
                let body = format!(r#"{{"sha256":"{sha}","version":"{version}"}}"#);
                if let Some(parent) = marker_path.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                let _ = fs::write(marker_path, body);
            }
            let _ = proxy.send_event(Msg::Progress(1.0, if ok { "Opening Fridae".into() } else { "Some files could not be replaced. Opening anyway".into() }));
            if relaunch {
                if is_mac_app_bundle(&target) {
                    if cfg!(target_os = "macos") && Path::new("/usr/bin/open").is_file() {
                        let _ = Command::new("/usr/bin/open").arg("-n").arg(&target).start();
                    } else {
                        let exe = target.join("Contents").join("MacOS").join(EXE_NAME);
                        let _ = Command::new(&exe).start();
                    }
                } else {
                    // the new name once it is copied in; the old one only if this update did not carry the new program
                    let exe = Some(target.join(EXE_NAME)).filter(|p| p.is_file()).unwrap_or_else(|| target.join(OLD_EXE_NAME));
                    let _ = Command::new(&exe).current_dir(&target).start();
                }
            }
            thread::sleep(Duration::from_millis(if ok { 900 } else { 2500 }));
            let _ = proxy.send_event(Msg::Close);
        }
    };

    let window = WindowBuilder::new()
        .with_title("Updating Fridae")
        .with_inner_size(LogicalSize::new(380.0, 220.0))
        .with_resizable(false)
        .with_decorations(false)
        .with_always_on_top(true)
        .build(&event_loop);
    let Ok(window) = window else {
        worker(); // no window possible: still install
        return;
    };
    if let Some(monitor) = window.current_monitor() {
        let (m, w) = (monitor.size(), window.outer_size());
        let pos = monitor.position();
        window.set_outer_position(tao::dpi::PhysicalPosition::new(pos.x + (m.width as i32 - w.width as i32) / 2, pos.y + (m.height as i32 - w.height as i32) / 2));
    }
    #[cfg(windows)]
    {
        use tao::platform::windows::WindowExtWindows;
        round_corners(window.hwnd() as isize);
    }
    // the page's own data, in a new folder of this run's (the shared temporary folder is anyone's on Linux)
    let data = env::temp_dir().join(format!("fridae-update-webview-{}", crate::paths::random_hex(1)));
    let _ = make_private_dir(&data);
    let mut context = WebContext::new(Some(data));
    #[allow(unused_mut)]
    let mut builder = WebViewBuilder::new_with_web_context(&mut context).with_html(page(&version));
    #[cfg(not(target_os = "macos"))]
    {
        builder = builder.with_background_color((12, 12, 13, 255));
    }
    #[cfg(target_os = "macos")]
    let builder = {
        use wry::WebViewBuilderExtMacos;
        let builder = builder.with_background_throttling(wry::BackgroundThrottlingPolicy::Disabled);
        match crate::window::make_mac_high_refresh_config() {
            Some((cfg, _)) => builder.with_webview_configuration(cfg),
            None => builder,
        }
    };
    // Linux: inside the window's GTK box (Wayland and X11), as in main.rs
    #[cfg(target_os = "linux")]
    let view = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        match window.default_vbox() {
            Some(vbox) => builder.build_gtk(vbox),
            None => builder.build(&window),
        }
    }
    .ok();
    #[cfg(not(target_os = "linux"))]
    let view = builder.build(&window).ok();
    #[cfg(target_os = "macos")]
    if let Some(ref wv) = view {
        crate::window::apply_mac_opaque_backdrop(&window, wv, false);
    }
    thread::spawn(worker);
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(Msg::Progress(f, text)) => {
                if let Some(v) = &view {
                    let _ = v.evaluate_script(&format!("set({f},{})", serde_json::Value::String(text)));
                }
            }
            // Alt+F4 is ignored: closing halfway through the copy would leave a broken install
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {}
            Event::UserEvent(Msg::Close) => *control_flow = ControlFlow::Exit,
            _ => {}
        }
    });
}

/// A new folder only this user may open (on a Mac and Linux); never one that was there already.
fn make_private_dir(dir: &Path) -> std::io::Result<()> {
    let mut b = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(dir)
}

/// Windows 11 rounded corners for the borderless splash.
#[cfg(windows)]
fn round_corners(hwnd: isize) {
    #[link(name = "dwmapi", kind = "raw-dylib")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(hwnd: isize, attr: u32, value: *const core::ffi::c_void, size: u32) -> i32;
    }
    let round: u32 = 2;
    unsafe {
        DwmSetWindowAttribute(hwnd, 33, (&raw const round).cast(), 4);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_folders_are_inside_the_install_folder_only() {
        let (source, target) = (Path::new("/dl/Fridae Studios"), Path::new("/apps/Fridae Studios"));
        let dirs = stale_folders(source, target, |_| false);
        assert_eq!(dirs.len(), STALE.len());
        for (d, name) in dirs.iter().zip(STALE) {
            assert_eq!(d, &target.join("_internal").join(name));
            assert!(d.starts_with(target.join("_internal")));
        }
        // a folder the new version still ships is kept
        let keep = stale_folders(source, target, |p| p.ends_with("guides") || p.to_string_lossy().contains("vault"));
        assert_eq!(keep, vec![target.join("_internal").join("skills"), target.join("_internal").join("team")]);
        // never when the download folder is the install folder
        assert!(stale_folders(target, target, |_| false).is_empty());
    }

    #[test]
    fn the_same_folder_written_two_ways_is_never_copied_onto_itself() {
        let root = env::temp_dir().join(format!("fridae-splash-same-{}", std::process::id()));
        let inner = root.join("app");
        fs::create_dir_all(&inner).unwrap();
        assert!(same_folder(&inner, &root.join(".").join("app")));
        assert!(same_folder(&inner, &inner.join("..").join("app")));
        assert!(!same_folder(&inner, &root));
        assert!(stale_folders(&inner, &root.join("app").join("."), |_| false).is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn no_process_is_not_waited_for_and_links_to_folders_are_not_followed() {
        let start = std::time::Instant::now();
        wait_for_exit(0, 5);
        wait_for_exit(u32::MAX, 5);
        assert!(start.elapsed() < Duration::from_secs(1), "0 is every process of the group: never waited on");
        let root = env::temp_dir().join(format!("fridae-splash-links-{}", std::process::id()));
        let (src, elsewhere) = (root.join("src"), root.join("elsewhere"));
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&elsewhere).unwrap();
        fs::write(src.join("a"), b"a").unwrap();
        fs::write(elsewhere.join("secret"), b"s").unwrap();
        std::os::unix::fs::symlink(&elsewhere, src.join("dir-link")).unwrap();
        std::os::unix::fs::symlink(&src, src.join("loop")).unwrap();
        // a link to a file elsewhere is not copied in; one to a file of the update's own is
        std::os::unix::fs::symlink(elsewhere.join("secret"), src.join("file-link")).unwrap();
        std::os::unix::fs::symlink(src.join("a"), src.join("b")).unwrap();
        let mut out = Vec::new();
        files_under(&src, &mut out);
        out.sort();
        assert_eq!(out, vec![src.join("a"), src.join("b")]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn remove_stale_needs_the_app_in_the_folder() {
        let root = env::temp_dir().join(format!("fridae splash test é {}", std::process::id()));
        let (source, target) = (root.join("new"), root.join("old"));
        fs::create_dir_all(source.join("_internal").join("vault")).unwrap();
        fs::create_dir_all(target.join("_internal").join("skills").join("a")).unwrap();
        fs::create_dir_all(target.join("_internal").join("vault")).unwrap();
        remove_stale(&source, &target);
        assert!(target.join("_internal").join("skills").exists(), "no app program here: nothing removed");
        fs::write(target.join(OLD_EXE_NAME), b"").unwrap();
        assert!(has_program(&target), "an install folder from before the rename holds the old program only");
        remove_stale(&source, &target);
        assert!(!target.join("_internal").join("skills").exists());
        assert!(target.join("_internal").join("vault").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn mac_app_bundle_swaps_atomically() {
        let root = env::temp_dir().join(format!("fridae-mac-swap-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let src_app = root.join("stage").join("Fridae.app");
        let dst_app = root.join("Applications").join("Fridae.app");
        fs::create_dir_all(src_app.join("Contents").join("MacOS")).unwrap();
        fs::create_dir_all(dst_app.join("Contents").join("MacOS")).unwrap();
        fs::write(src_app.join("Contents").join("MacOS").join(EXE_NAME), b"new-bin").unwrap();
        fs::write(dst_app.join("Contents").join("MacOS").join(EXE_NAME), b"old-bin").unwrap();
        assert_eq!(mac_app_root(&src_app.join("Contents").join("MacOS")), Some(src_app.clone()));
        assert!(install(&src_app.join("Contents").join("MacOS"), &dst_app, 0, |_, _| {}));
        assert_eq!(fs::read(dst_app.join("Contents").join("MacOS").join(EXE_NAME)).unwrap(), b"new-bin");
        let _ = fs::remove_dir_all(&root);
    }
}
