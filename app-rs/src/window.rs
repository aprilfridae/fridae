//! The app's window (the `window` feature): the page in a native web view, its own top bar's presses, and the
//! event loop. Without the feature the app is only ever headless (headless.rs).
use super::*;

use tao::{
    dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize},
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::{Icon, ResizeDirection, Theme, Window, WindowBuilder},
};
use wry::{PageLoadEvent, WebContext, WebViewBuilder};

/* What reaches the event loop from elsewhere: the end (a developer's timer), or a press on the window's own bar,
   which the page draws on Windows in place of the system's title bar (`window.ipc.postMessage("win:...")`). */
pub(crate) enum Ui {
    Quit,
    Drag,
    Minimize,
    Maximize,
    Close,
    ResizeTop,
    /// the Mac's green button, which the page draws: full screen, or back
    Full,
    /// a page load finished (the first, or a reload): tell the page whether the window is full screen or maximised
    Loaded,
    /// the text-size setting (1.0 is 100%): the web view's own zoom, so the page lays out for the narrower window it
    /// now has (its width rules apply) and lines stay sharp, where scaling the page itself did neither
    Zoom(f64),
    /// a desktop alert for a chat that needs the user: the Dock icon bounces once, the taskbar button flashes
    Attention,
    /// a desktop alert was clicked: the window comes to the front
    Front,
    /// the Mac's View menu: the page's text size one step bigger (10) or smaller (-10), or back to 100% (0), through
    /// the page's own setting, as Cmd+= and Cmd+- in the page do
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    ScaleBy(i32),
    SyncTray(bool),
    /// Show or hide the OS-level transparent always-on-top Computer Use Guide overlay over external apps.
    SyncSkydiveOverlay { show: bool, full_screen: bool },
    /// Show, resize, or collapse the Notch / Dynamic Island status overlay (macOS NSPanel / cross-platform top-center pill).
    SyncIslandOverlay { show: bool, expanded: bool, interactive_mouse: bool, visual_state: String },
}

static UI_PROXY: std::sync::OnceLock<std::sync::Mutex<Option<tao::event_loop::EventLoopProxy<Ui>>>> = std::sync::OnceLock::new();

pub fn sync_background_mode(on: bool) {
    if let Some(lock) = UI_PROXY.get()
        && let Ok(guard) = lock.lock()
        && let Some(proxy) = guard.as_ref()
    {
        let _ = proxy.send_event(Ui::SyncTray(on));
    }
}

pub fn sync_skydive_overlay(show: bool, full_screen: bool) {
    if let Some(lock) = UI_PROXY.get()
        && let Ok(guard) = lock.lock()
        && let Some(proxy) = guard.as_ref()
    {
        let _ = proxy.send_event(Ui::SyncSkydiveOverlay { show, full_screen });
    }
}

pub fn sync_island_overlay(show: bool, expanded: bool, interactive_mouse: bool, visual_state: String) {
    if let Some(lock) = UI_PROXY.get()
        && let Ok(guard) = lock.lock()
        && let Some(proxy) = guard.as_ref()
    {
        let _ = proxy.send_event(Ui::SyncIslandOverlay { show, expanded, interactive_mouse, visual_state });
    }
}

pub fn focus_main_window() {
    if let Some(lock) = UI_PROXY.get()
        && let Ok(guard) = lock.lock()
        && let Some(proxy) = guard.as_ref()
    {
        let _ = proxy.send_event(Ui::Front);
    }
}

/* ---------- where the window was: its place, size and whether it filled the screen, kept across restarts ---------- */

/// The window as it was last left: its top-left corner and its size in the system's own units (points on a Mac,
/// pixels elsewhere, as tao gives them there), and whether it was maximised. The place and size are the window's
/// ordinary ones, from before it was maximised, so un-maximising after a restart goes back to them.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    max: bool,
    has_pos: bool,
}

/// On a Mac tao's positions are points (its pixels are points times the screen's scale); elsewhere pixels are the
/// system's own.
const IN_POINTS: bool = cfg!(target_os = "macos");

/// window.json, beside the web view's own data (`run`)
fn place_file() -> std::path::PathBuf {
    if paths::packaged() { PATHS.home.join("window.json") } else { paths::work("window.json") }
}

/// The kept place, if there is one that makes sense (a size no smaller than the window allows, numbers that are numbers).
/// Missing/null `x`/`y` (e.g. Wayland where global coordinates are unavailable) restores size and maximised state only.
fn place_from(text: &str) -> Option<Place> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let w = v["w"].as_f64()?;
    let h = v["h"].as_f64()?;
    let max = v["max"].as_bool().unwrap_or(false);
    let place = |n: f64| n.is_finite() && n.abs() <= 100_000.0;
    let size = |n: f64| n.is_finite() && (300.0..=100_000.0).contains(&n);
    if !size(w) || !size(h) {
        return None;
    }
    let (x, y, has_pos) = match (v.get("x"), v.get("y")) {
        (None | Some(serde_json::Value::Null), None | Some(serde_json::Value::Null)) => (0.0, 0.0, false),
        (Some(vx), Some(vy)) => {
            let (x, y) = (vx.as_f64()?, vy.as_f64()?);
            if !place(x) || !place(y) {
                return None;
            }
            (x, y, true)
        }
        _ => return None,
    };
    Some(Place { x, y, w, h, max, has_pos })
}

fn place_text(p: &Place) -> String {
    if p.has_pos {
        serde_json::json!({"x": p.x, "y": p.y, "w": p.w, "h": p.h, "max": p.max}).to_string()
    } else {
        serde_json::json!({"w": p.w, "h": p.h, "max": p.max}).to_string()
    }
}

/// Whether enough of the window's top is on one of the screens (`x, y, w, h` each, in the same units) to reach its
/// bar and move it, and its top edge isn't buried off-top behind the macOS menu bar.
#[cfg(test)]
fn on_a_screen(p: &Place, screens: &[(f64, f64, f64, f64)]) -> bool {
    matched_screen(p, screens).is_some()
}

fn matched_screen(p: &Place, screens: &[(f64, f64, f64, f64)]) -> Option<(f64, f64, f64, f64)> {
    screens.iter().copied().find(|&(sx, sy, sw, sh)| {
        let wide = (p.x + p.w).min(sx + sw) - p.x.max(sx);
        let tall = (p.y + 40.0).min(sy + sh) - p.y.max(sy);
        p.y >= sy - 10.0 && wide >= p.w.min(100.0) && tall >= 20.0
    })
}

/// Clamps restored place and size to the matched monitor so unplugging an external display never leaves an
/// oversized window or unreachable titlebar.
fn fit_to_screen(p: Place, screens: &[(f64, f64, f64, f64)]) -> Option<Place> {
    if !p.has_pos {
        let &(_, sy, sw, sh) = screens.first()?;
        let top = if cfg!(target_os = "macos") && sy == 0.0 { sy + 24.0 } else { sy };
        let usable_h = (sh - (top - sy)).max(480.0);
        let w = p.w.min(sw).max(520.0_f64.min(sw));
        let h = p.h.min(usable_h).max(480.0_f64.min(usable_h));
        return Some(Place { x: 0.0, y: 0.0, w, h, max: p.max, has_pos: false });
    }
    let (sx, sy, sw, sh) = matched_screen(&p, screens)?;
    let top = if cfg!(target_os = "macos") && sy == 0.0 { sy + 24.0 } else { sy };
    let usable_h = (sh - (top - sy)).max(480.0);
    let w = p.w.min(sw).max(520.0_f64.min(sw));
    let h = p.h.min(usable_h).max(480.0_f64.min(usable_h));
    let x = p.x.clamp(sx, (sx + sw - w).max(sx));
    let y = p.y.clamp(top, (sy + sh - h).max(top));
    Some(Place { x, y, w, h, max: p.max, has_pos: true })
}

/// The screens as `x, y, w, h`, in the units a place is kept in.
fn screens_of(monitors: impl Iterator<Item = tao::monitor::MonitorHandle>) -> Vec<(f64, f64, f64, f64)> {
    monitors
        .map(|m| {
            let (pos, size, k) = (m.position(), m.size(), if IN_POINTS { m.scale_factor() } else { 1.0 });
            (pos.x as f64 / k, pos.y as f64 / k, size.width as f64 / k, size.height as f64 / k)
        })
        .collect()
}

/// The window's ordinary place and size now; None while it is maximised, full screen or minimised (its place then is
/// not one to come back to).
fn place_now(window: &Window) -> Option<Place> {
    if window.is_maximized() || window.is_minimized() || window.fullscreen().is_some() {
        return None;
    }
    let pos = window.outer_position().ok();
    let size = window.inner_size();
    let k = if IN_POINTS { window.scale_factor() } else { 1.0 };
    Some(Place {
        x: pos.map_or(0.0, |p| p.x as f64 / k),
        y: pos.map_or(0.0, |p| p.y as f64 / k),
        w: size.width as f64 / k,
        h: size.height as f64 / k,
        max: false,
        has_pos: pos.is_some(),
    })
}

/// Keep where the window is, as the app closes: its last ordinary place, and whether it is maximised now.
fn keep_place(window: &Window, normal: Option<Place>) {
    if let Some(p) = place_now(window).or(normal) {
        let _ = crate::promo::write_atomic(&place_file(), place_text(&Place { max: window.is_maximized(), ..p }).as_bytes());
    }
}

/// "win:zoom|1.3" -> 1.3, kept to the setting's own range (70% to 200%)
fn zoom_of(msg: &str) -> Option<f64> {
    let z: f64 = msg.strip_prefix("win:zoom|")?.parse().ok()?;
    if z.is_finite() { Some(z.clamp(0.7, 2.0)) } else { None }
}

fn window_icon() -> Option<Icon> {
    let img = image::open(PATHS.kit.join("ui").join("fridae.ico")).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    Icon::from_rgba(img.into_raw(), w, h).ok()
}

fn find_browser() -> Option<std::path::PathBuf> {
    let local = env::var("LOCALAPPDATA").unwrap_or_default();
    let windows = [
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe".to_string(),
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe".to_string(),
        r"C:\Program Files\Google\Chrome\Application\chrome.exe".to_string(),
        r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe".to_string(),
        format!(r"{local}\Google\Chrome\Application\chrome.exe"),
    ];
    let fixed: &[String] = if cfg!(windows) { &windows } else { &[] };
    fixed.iter().map(std::path::PathBuf::from).find(|p| p.exists()).or_else(|| paths::BROWSERS.iter().find_map(|name| paths::which(name)))
}

/// Set GLib's program name and GDK's WM_CLASS before GTK/tao initializes so Wayland compositors
/// (Hyprland, niri, Sway, GNOME) and X11 WMs consistently receive `app_id` / `WM_CLASS` = `"fridae"`.
#[cfg(target_os = "linux")]
fn set_linux_app_id() {
    use std::ffi::{CStr, c_char, c_void};

    unsafe fn call_str(libs: &[&CStr], sym_name: &CStr, value: &CStr) {
        for lib_name in libs {
            let lib = unsafe { libc::dlopen(lib_name.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) };
            if lib.is_null() {
                continue;
            }
            let p: *mut c_void = unsafe { libc::dlsym(lib, sym_name.as_ptr()) };
            if !p.is_null() {
                let f: unsafe extern "C" fn(*const c_char) = unsafe { std::mem::transmute_copy(&p) };
                unsafe { f(value.as_ptr()) };
            }
            unsafe { libc::dlclose(lib) };
            if !p.is_null() {
                return;
            }
        }
    }

    unsafe {
        call_str(&[c"libglib-2.0.so.0", c"libglib-2.0.so"], c"g_set_prgname", c"fridae");
        call_str(&[c"libgdk-3.so.0", c"libgdk-3.so"], c"gdk_set_program_class", c"fridae");
    }
}

/// Voice messages (ui/src/chat/voiceNote.ts) record from the microphone. WebKitGTK refuses every microphone request the
/// app does not answer (2.54: the page gets NotAllowedError), and older versions also leave `navigator.mediaDevices`
/// out until `enable-media-stream` is on. So it is turned on here before the page is opened (WebKit settles once per
/// page whether the page has it), and the app's own page, at the address the window opens, gets the microphone for
/// sound only; any other page, and the camera, are refused. Checked against WebKitGTK 2.54 in the build image
/// (2026-12-12): unanswered, NotAllowedError; answered this way, a live audio track.
#[cfg(target_os = "linux")]
fn allow_page_microphone(view: &wry::WebView, page: &str) {
    use webkit2gtk::glib::prelude::Cast;
    use webkit2gtk::{PermissionRequestExt, SettingsExt, UserMediaPermissionRequest, UserMediaPermissionRequestExt, WebViewExt};
    use wry::WebViewExtUnix;

    let wv = view.webview();
    if let Some(settings) = WebViewExt::settings(&wv) {
        settings.set_enable_media_stream(true);
    }
    let ours = page_origin(page).to_owned();
    wv.connect_permission_request(move |wv, request| {
        let Some(media) = request.downcast_ref::<UserMediaPermissionRequest>() else {
            return false; // not the microphone or camera: WebKit's own answer
        };
        let from_page = WebViewExt::uri(wv).is_some_and(|u| page_origin(&u) == ours);
        if from_page && media.is_for_audio_device() && !media.is_for_video_device() {
            request.allow();
        } else {
            request.deny();
        }
        true
    });
}

/// `scheme://host[:port]` of an address (its origin, as written), so a page from anywhere else never passes for ours.
#[cfg_attr(not(any(test, target_os = "linux")), allow(dead_code))]
pub(crate) fn page_origin(url: &str) -> &str {
    let start = url.find("://").map_or(0, |i| i + 3);
    let end = url[start..].find(['/', '?', '#']).map_or(url.len(), |i| start + i);
    &url[..end]
}

/// Match the title bar / backdrop to the page (Windows 10/11).
/// When `transparent` is false, applies dark immersive mode and the opaque dark caption color (`DWMWA_CAPTION_COLOR`).
/// When `transparent` is true, skips the opaque caption color, extends the DWM glass frame into the client area
/// (`MARGINS { -1, -1, -1, -1 }`), and requests Windows 11 Acrylic (`DWMWA_SYSTEMBACKDROP_TYPE` attr 38 = 3, gracefully
/// ignored on Windows 10 where attr 38 returns an error HRESULT).
#[cfg(windows)]
fn style_win_frame(hwnd: isize, transparent: bool) {
    #[repr(C)]
    struct Margins {
        left: i32,
        right: i32,
        top: i32,
        bottom: i32,
    }
    #[link(name = "dwmapi", kind = "raw-dylib")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(hwnd: isize, attr: u32, value: *const core::ffi::c_void, size: u32) -> i32;
        fn DwmExtendFrameIntoClientArea(hwnd: isize, margins: *const Margins) -> i32;
    }
    let on: i32 = 1;
    unsafe {
        for attr in [20, 19] {
            let _ = DwmSetWindowAttribute(hwnd, attr, (&raw const on).cast(), 4);
        }
        if transparent {
            let margins = Margins { left: -1, right: -1, top: -1, bottom: -1 };
            let _ = DwmExtendFrameIntoClientArea(hwnd, &raw const margins);
            let acrylic: i32 = 3; // DWMWA_SYSTEMBACKDROP_TYPE (38) = DWMSBT_TRANSIENTWINDOW (Acrylic)
            let _ = DwmSetWindowAttribute(hwnd, 38, (&raw const acrylic).cast(), 4);
        } else {
            let color: u32 = 0x000D_0C0C; // BGR of #0c0c0d (DWMWA_CAPTION_COLOR)
            let _ = DwmSetWindowAttribute(hwnd, 35, (&raw const color).cast(), 4);
        }
    }
}

/// Show the page at `url` in the window until it is closed.
pub fn run(url: String) {
    #[cfg(target_os = "linux")]
    set_linux_app_id();
    let event_loop = EventLoopBuilder::<Ui>::with_user_event().build();
    let icon = window_icon();
    let theme_prefs = crate::user_theme::load_prefs();
    let transparent = theme_prefs.transparent;
    let builder = WindowBuilder::new()
        .with_title(APP)
        .with_inner_size(LogicalSize::new(1180.0, 820.0))
        .with_min_inner_size(LogicalSize::new(520.0, 480.0))
        .with_theme(Some(Theme::Dark))
        .with_transparent(transparent)
        .with_window_icon(icon);
    // where the window was left last time, clamped onto an active screen; else the first time's size, centred
    let screens = screens_of(event_loop.available_monitors());
    let kept = fs::read_to_string(place_file()).ok().and_then(|t| place_from(&t)).and_then(|p| fit_to_screen(p, &screens));
    let builder = match kept {
        Some(p) if IN_POINTS => {
            let b = builder.with_inner_size(LogicalSize::new(p.w, p.h)).with_maximized(p.max);
            if p.has_pos { b.with_position(LogicalPosition::new(p.x, p.y)) } else { b }
        }
        Some(p) => {
            let b = builder.with_inner_size(PhysicalSize::new(p.w, p.h)).with_maximized(p.max);
            if p.has_pos { b.with_position(PhysicalPosition::new(p.x, p.y)) } else { b }
        }
        None => builder,
    };
    let init_max = kept.is_some_and(|p| p.max);
    // On Windows the page's own top bar is the window's: no system title bar over it (the page draws minimise,
    // maximise and close, and its empty parts move the window). The frame stays, unseen, for resizing and the shadow.
    #[cfg(windows)]
    let builder = {
        use tao::platform::windows::WindowBuilderExtWindows;
        builder.with_decorations(false).with_undecorated_shadow(true)
    };
    // On the Mac the page runs up under a see-through title bar, so the window is one piece, and the page moves the
    // window. The close, minimise and full screen buttons are the system's own, moved down into the middle of the
    // page's 48 px top bar (the close button's middle 24 px from the top, as the page leaves room for).
    #[cfg(target_os = "macos")]
    let builder = {
        use tao::platform::macos::WindowBuilderExtMacOS;
        builder
            .with_titlebar_transparent(true)
            .with_title_hidden(true)
            .with_fullsize_content_view(true)
            .with_traffic_light_inset(tao::dpi::LogicalPosition::new(16.0, 24.0))
    };
    #[cfg(target_os = "linux")]
    let builder = if theme_prefs.frameless_linux { builder.with_decorations(false) } else { builder };
    let window = builder.build(&event_loop).expect("could not create the window");
    #[cfg(windows)]
    {
        use tao::platform::windows::WindowExtWindows;
        style_win_frame(window.hwnd() as isize, transparent);
    }
    let data = if paths::packaged() { PATHS.home.join("webview") } else { paths::work("webview") };
    let mut context = WebContext::new(Some(data));
    let bg = if transparent { (0, 0, 0, 0) } else { (12, 12, 13, 255) };
    let mut builder = WebViewBuilder::new_with_web_context(&mut context).with_transparent(transparent);
    // Linux opens the page only once its microphone is switched on (allow_page_microphone, below the build)
    if !cfg!(target_os = "linux") {
        builder = builder.with_url(&url);
    }
    if should_set_wry_bg_color(cfg!(target_os = "macos"), transparent) {
        builder = builder.with_background_color(bg);
    }
    #[cfg(target_os = "macos")]
    let builder = {
        use wry::WebViewBuilderExtMacos;
        let builder = builder.with_background_throttling(wry::BackgroundThrottlingPolicy::Disabled);
        match make_mac_high_refresh_config() {
            Some((cfg, disabled)) => {
                if !disabled {
                    eprintln!("[fridae] warning: could not disable WebKit 60fps throttle in pre-init WKPreferences");
                }
                builder.with_webview_configuration(cfg)
            }
            None => builder,
        }
    };
    // every system: the page's messages to the window (its bar's buttons, the text-size zoom). Linux keeps the system's
    // own title bar (GTK draws it), so no __fridaeFrame there and the page draws no bar of its own.
    let builder = {
        let proxy = event_loop.create_proxy();
        let load_proxy = proxy.clone();
        // __fridaeZoom: this window zooms the page for the text-size setting (ui/index.html, setScale)
        let frame = if cfg!(windows) {
            format!("window.__fridaeFrame = true; window.__fridaeZoom = true; window.__fridaeMax = {init_max}; window.__fridaeTransparent = {transparent};")
        } else if cfg!(target_os = "macos") {
            format!("window.__fridaeFrame = 'mac'; window.__fridaeZoom = true; window.__fridaeMax = {init_max}; window.__fridaeTransparent = {transparent};")
        } else {
            format!("window.__fridaeZoom = true; window.__fridaeMax = {init_max}; window.__fridaeTransparent = {transparent};")
        };
        builder
            .with_initialization_script(&frame)
            .with_on_page_load_handler(move |event, _| {
                if matches!(event, PageLoadEvent::Finished) {
                    let _ = load_proxy.send_event(Ui::Loaded);
                }
            })
            .with_ipc_handler(move |req: wry::http::Request<String>| {
                let ui = match req.body().as_str() {
                    "win:drag" => Ui::Drag,
                    "win:min" => Ui::Minimize,
                    "win:max" => Ui::Maximize,
                    "win:close" => Ui::Close,
                    "win:resize-top" => Ui::ResizeTop,
                    "win:full" => Ui::Full,
                    other => match zoom_of(other) {
                        Some(z) => Ui::Zoom(z),
                        None => return,
                    },
                };
                let _ = proxy.send_event(ui);
            })
    };
    // videos and music dropped on the window are used by path, never uploaded; other drops go to the page as before.
    // Not on Windows: there wry's handler replaces WebView2's own, which would stop cards dragging on the board, so a
    // dropped video reaches the page, which points to Add clips instead.
    #[cfg(not(windows))]
    let builder = builder.with_drag_drop_handler(|e| match e {
        wry::DragDropEvent::Drop { paths, .. } => promo::dropped(paths),
        _ => false,
    });
    // Linux: inside the window's GTK box, which works on Wayland as well as X11 (wry's `build` is X11 only there)
    #[cfg(target_os = "linux")]
    let built = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        match window.default_vbox() {
            Some(vbox) => builder.build_gtk(vbox),
            None => builder.build(&window),
        }
    };
    #[cfg(not(target_os = "linux"))]
    let built = builder.build(&window);
    let _webview = match built {
        Ok(view) => view,
        Err(_) => {
            // no web view on this computer (WebView2 on Windows, WebKitGTK on Linux): show the page in Edge, Chrome or
            // Chromium instead, or in the default browser
            window.set_visible(false);
            match find_browser() {
                Some(browser) => {
                    let profile = paths::work("ui-profile");
                    let _ = std::process::Command::new(browser)
                        .arg(format!("--app={url}"))
                        .arg("--window-size=1180,820")
                        .arg(format!("--user-data-dir={}", profile.display()))
                        .run_status();
                }
                None => {
                    let _ = crate::paths::open_that(&url);
                    // until told to stop (Ctrl+C, or the system ending it), then closed as quitting does
                    crate::headless::sleep_until_stopped();
                }
            }
            crate::remote_host::stop_for_exit();
            agents::shut_down();
            crate::headless::stopped();
            return;
        }
    };
    #[cfg(target_os = "linux")]
    {
        allow_page_microphone(&_webview, &url);
        if let Err(e) = _webview.load_url(&url) {
            eprintln!("[fridae] could not open the page in the window: {e}");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if !enable_mac_high_refresh(&_webview) {
            eprintln!("[fridae] warning: could not verify WebKit 60fps throttle disabled on WKWebView");
        }
        apply_mac_opaque_backdrop(&window, &_webview, transparent);
    }

    // developer aids: say where the page is, and close after a while through the normal closing path
    if let Ok(path) = env::var("FRIDAE_URL_FILE") {
        let _ = fs::write(path, &url);
    }
    if let Some(secs) = env::var("FRIDAE_QUIT_AFTER").ok().and_then(|v| v.parse::<u64>().ok()) {
        let proxy = event_loop.create_proxy();
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(secs));
            let _ = proxy.send_event(Ui::Quit);
        });
    }
    // desktop alerts (alerts.rs): whether the window is in front, and what they ask of it
    alerts::FOCUSED.store(window.is_focused(), std::sync::atomic::Ordering::Relaxed);
    {
        let proxy = event_loop.create_proxy();
        alerts::set_window(move |ask| {
            let _ = proxy.send_event(match ask {
                alerts::WindowAsk::Attention => Ui::Attention,
                alerts::WindowAsk::Front => Ui::Front,
            });
        });
    }
    let mut was_max = window.is_maximized();
    let mut was_full = window.fullscreen().is_some();
    *UI_PROXY.get_or_init(|| std::sync::Mutex::new(None)).lock().unwrap_or_else(|e| e.into_inner()) = Some(event_loop.create_proxy());
    let mut tray = crate::tray::Tray::new(event_loop.create_proxy());
    let mut tray_inited = false;
    // the page's text size, which the Mac's window buttons follow
    #[cfg_attr(not(target_os = "macos"), allow(unused_assignments, unused_variables, unused_mut))]
    let mut zoom = 1.0f64;
    #[cfg(target_os = "macos")]
    place_mac_buttons(&window, zoom);
    // the window's last ordinary place (kept as the app closes), and what the Mac's View menu sends
    let mut normal = place_now(&window).or(kept);
    #[cfg(target_os = "macos")]
    let menu_proxy = event_loop.create_proxy();
    // closing has been done (every agent stopped): never twice
    let mut closed = false;
    let overlay_url = if url.contains('?') {
        format!("{url}&skydive_overlay=1")
    } else {
        format!("{url}?skydive_overlay=1")
    };
    let island_url = if url.contains('?') {
        format!("{url}&island_overlay=1")
    } else {
        format!("{url}?island_overlay=1")
    };
    let overlay_data = if paths::packaged() { PATHS.home.join("webview-overlay") } else { paths::work("webview-overlay") };
    let mut overlay_ctx = WebContext::new(Some(overlay_data));
    let mut overlay: Option<(Window, wry::WebView)> = None;
    let island_data = if paths::packaged() { PATHS.home.join("webview-island") } else { paths::work("webview-island") };
    let mut island_ctx = WebContext::new(Some(island_data));
    #[cfg(target_os = "macos")]
    let mut mac_island: Option<crate::macos_island::MacIslandOverlay> = None;
    #[cfg(not(target_os = "macos"))]
    let mut island_win: Option<(Window, wry::WebView)> = None;
    let main_id = window.id();
    event_loop.run(move |event, elwt, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent { window_id, event: WindowEvent::CloseRequested, .. } if window_id != main_id => {
                if let Some((ref ov, _)) = overlay
                    && ov.id() == window_id
                {
                    ov.set_visible(false);
                }
                #[cfg(not(target_os = "macos"))]
                if let Some((ref iw, _)) = island_win
                    && iw.id() == window_id
                {
                    iw.set_visible(false);
                }
            }
            Event::WindowEvent { window_id, event: WindowEvent::CloseRequested, .. } if window_id == main_id => {
                if paths::background_mode_on() && (cfg!(target_os = "macos") || tray.active()) {
                    keep_place(&window, normal);
                    alerts::FOCUSED.store(false, std::sync::atomic::Ordering::Relaxed);
                    window.set_visible(false);
                } else {
                    tray.sync(false);
                    keep_place(&window, normal);
                    crate::remote_host::stop_for_exit();
                    agents::shut_down();
                    closed = true;
                    *control_flow = ControlFlow::Exit;
                }
            }
            Event::UserEvent(Ui::Close) => {
                if paths::background_mode_on() && (cfg!(target_os = "macos") || tray.active()) {
                    keep_place(&window, normal);
                    alerts::FOCUSED.store(false, std::sync::atomic::Ordering::Relaxed);
                    window.set_visible(false);
                } else {
                    tray.sync(false);
                    keep_place(&window, normal);
                    crate::remote_host::stop_for_exit();
                    agents::shut_down();
                    closed = true;
                    *control_flow = ControlFlow::Exit;
                }
            }
            Event::UserEvent(Ui::Quit) => {
                tray.sync(false);
                keep_place(&window, normal);
                // no other computer is served while the app goes (nor a handshake signed with a key about to be gone)
                crate::remote_host::stop_for_exit();
                agents::shut_down();
                closed = true;
                *control_flow = ControlFlow::Exit;
            }
            Event::Reopen { .. } => {
                window.set_visible(true);
                window.set_minimized(false);
                window.set_focus();
            }
            Event::UserEvent(Ui::SyncTray(on)) => {
                tray.sync(on);
            }
            Event::UserEvent(Ui::SyncIslandOverlay { show, expanded, interactive_mouse, visual_state }) => {
                #[cfg(target_os = "macos")]
                {
                    if show && mac_island.is_none() {
                        mac_island = crate::macos_island::MacIslandOverlay::new(&island_url, &mut island_ctx);
                    }
                    if let Some(ref mut isl) = mac_island {
                        isl.sync(show, expanded, interactive_mouse, &visual_state);
                    }
                }
                #[cfg(not(target_os = "macos"))]
                {
                    if !show {
                        if let Some((ref iw, _)) = island_win {
                            let _ = iw.set_ignore_cursor_events(true);
                            iw.set_visible(false);
                        }
                    } else {
                        let mon = elwt.primary_monitor().or_else(|| window.current_monitor());
                        let (scale, pos_px, sz_px) = if let Some(m) = mon {
                            (m.scale_factor().max(1.0), m.position(), m.size())
                        } else {
                            (1.0, PhysicalPosition::new(0, 0), PhysicalSize::new(1440, 900))
                        };
                        let lw = sz_px.width as f64 / scale;
                        let (w, h) = match (visual_state.as_str(), expanded) {
                            ("background", true) => (420.0f64.min(lw - 24.0), 268.0),
                            ("background", false) => (376.0f64.min(lw - 24.0), 48.0),
                            ("interactive", _) => (448.0f64.min(lw - 24.0), 80.0),
                            ("alert", _) => (396.0f64.min(lw - 24.0), 58.0),
                            _ => (380.0f64.min(lw - 24.0), 48.0),
                        };
                        let dx = ((lw - w) / 2.0 * scale).round() as i32;
                        let dy = (10.0 * scale).round() as i32;
                        if island_win.is_none() {
                            let b = WindowBuilder::new()
                                .with_title("Fridae Dynamic Island")
                                .with_decorations(false)
                                .with_transparent(true)
                                .with_always_on_top(true)
                                .with_focused(false)
                                .with_resizable(false)
                                .with_visible(false)
                                .with_inner_size(LogicalSize::new(w, h));
                            if let Ok(iw) = b.build(elwt) {
                                let _ = iw.set_ignore_cursor_events(!interactive_mouse);
                                let wv_b = WebViewBuilder::new_with_web_context(&mut island_ctx)
                                    .with_transparent(true)
                                    .with_background_color((0, 0, 0, 0))
                                    .with_url(&island_url);
                                #[cfg(target_os = "linux")]
                                let built_iw = {
                                    use tao::platform::unix::WindowExtUnix;
                                    use wry::WebViewBuilderExtUnix;
                                    match iw.default_vbox() {
                                        Some(vbox) => wv_b.build_gtk(vbox),
                                        None => wv_b.build(&iw),
                                    }
                                };
                                #[cfg(not(target_os = "linux"))]
                                let built_iw = wv_b.build(&iw);
                                if let Ok(wv) = built_iw {
                                    island_win = Some((iw, wv));
                                }
                            }
                        }
                        if let Some((ref iw, _)) = island_win {
                            iw.set_inner_size(LogicalSize::new(w, h));
                            iw.set_outer_position(PhysicalPosition::new(pos_px.x + dx, pos_px.y + dy));
                            let _ = iw.set_ignore_cursor_events(!interactive_mouse);
                            iw.set_visible(true);
                        }
                    }
                }
            }
            Event::UserEvent(Ui::SyncSkydiveOverlay { show, full_screen }) => {
                if !show {
                    if let Some((ref ov, _)) = overlay {
                        ov.set_visible(false);
                    }
                } else {
                    let mon = window.current_monitor().or_else(|| elwt.primary_monitor());
                    let (scale, pos_px, sz_px) = if let Some(m) = mon {
                        (m.scale_factor().max(1.0), m.position(), m.size())
                    } else {
                        (1.0, PhysicalPosition::new(0, 0), PhysicalSize::new(1440, 900))
                    };
                    let lw = sz_px.width as f64 / scale;
                    let lh = sz_px.height as f64 / scale;
                    let (ow, oh, ox_px, oy_px) = if full_screen {
                        (lw.max(640.0), lh.max(480.0), pos_px.x, pos_px.y)
                    } else {
                        let w = 480.0f64.min(lw);
                        let h = 64.0f64;
                        let dx = ((lw - w) / 2.0 * scale).round() as i32;
                        let dy = (18.0 * scale).round() as i32;
                        (w, h, pos_px.x + dx, pos_px.y + dy)
                    };
                    if overlay.is_none() {
                        let ov_builder = WindowBuilder::new()
                            .with_title("Fridae Computer Use")
                            .with_decorations(false)
                            .with_transparent(true)
                            .with_always_on_top(true)
                            .with_focused(false)
                            .with_resizable(false)
                            .with_visible(false)
                            .with_inner_size(LogicalSize::new(ow, oh));
                        if let Ok(ov_win) = ov_builder.build(elwt) {
                            let _ = ov_win.set_ignore_cursor_events(true);
                            let wv_b = WebViewBuilder::new_with_web_context(&mut overlay_ctx)
                                .with_transparent(true)
                                .with_background_color((0, 0, 0, 0))
                                .with_url(&overlay_url);
                            #[cfg(target_os = "macos")]
                            let wv_b = {
                                use wry::WebViewBuilderExtMacos;
                                wv_b.with_background_throttling(wry::BackgroundThrottlingPolicy::Disabled)
                            };
                            #[cfg(target_os = "linux")]
                            let built_ov = {
                                use tao::platform::unix::WindowExtUnix;
                                use wry::WebViewBuilderExtUnix;
                                match ov_win.default_vbox() {
                                    Some(vbox) => wv_b.build_gtk(vbox),
                                    None => wv_b.build(&ov_win),
                                }
                            };
                            #[cfg(not(target_os = "linux"))]
                            let built_ov = wv_b.build(&ov_win);
                            if let Ok(ov_wv) = built_ov {
                                overlay = Some((ov_win, ov_wv));
                            }
                        }
                    }
                    if let Some((ref ov_win, _)) = overlay {
                        ov_win.set_inner_size(LogicalSize::new(ow, oh));
                        ov_win.set_outer_position(PhysicalPosition::new(ox_px, oy_px));
                        let _ = ov_win.set_ignore_cursor_events(true);
                        ov_win.set_visible(true);
                    }
                }
            }
            // the app ended another way: on Windows the user signing out or the computer shutting down (tao sends
            // this on WM_ENDSESSION and ends the process right after it), on a Mac quitting from the Dock. Closed as
            // quitting does, here and now
            Event::LoopDestroyed if !closed => {
                closed = true;
                tray.sync(false);
                keep_place(&window, normal);
                crate::remote_host::stop_for_exit();
                agents::shut_down();
            }
            Event::NewEvents(tao::event::StartCause::Init) => {
                if !tray_inited {
                    tray_inited = true;
                    tray.sync(paths::background_mode_on());
                }
                #[cfg(target_os = "macos")]
                mac_menu(menu_proxy.clone());
            }
            Event::UserEvent(Ui::Drag) => {
                let _ = window.drag_window();
            }
            Event::UserEvent(Ui::Full) => {
                let full = window.fullscreen().is_some();
                window.set_fullscreen(if full { None } else { Some(tao::window::Fullscreen::Borderless(None)) });
            }
            // the View menu: the page changes its own text size setting (ui/index.html, setScale), which then zooms
            // the web view through "win:zoom" as the setting always does
            Event::UserEvent(Ui::ScaleBy(step)) => {
                let _ = _webview.evaluate_script(&format!("typeof setScale === 'function' && typeof scale === 'number' && setScale({step} === 0 ? 100 : scale + {step})"));
            }
            Event::WindowEvent { window_id, event: WindowEvent::Moved(_), .. } if window_id == main_id => {
                normal = place_now(&window).or(normal);
            }
            Event::UserEvent(Ui::Zoom(z)) => {
                let _ = _webview.zoom(z);
                #[cfg(target_os = "macos")]
                {
                    zoom = z;
                    place_mac_buttons(&window, zoom);
                }
            }
            Event::UserEvent(Ui::Attention) => window.request_user_attention(Some(tao::window::UserAttentionType::Informational)),
            Event::UserEvent(Ui::Front) => {
                window.set_visible(true);
                window.set_minimized(false);
                window.set_focus();
            }
            Event::WindowEvent { window_id, event: WindowEvent::Focused(on), .. } if window_id == main_id => {
                alerts::FOCUSED.store(on, std::sync::atomic::Ordering::Relaxed);
                #[cfg(target_os = "macos")]
                place_mac_buttons(&window, zoom);
            }
            Event::UserEvent(Ui::Minimize) => window.set_minimized(true),
            Event::UserEvent(Ui::Maximize) => window.set_maximized(!window.is_maximized()),
            Event::UserEvent(Ui::ResizeTop) => {
                if !window.is_maximized() {
                    let _ = window.drag_resize_window(ResizeDirection::North);
                }
            }
            // the page's maximise button shows restore while the window fills the screen
            Event::WindowEvent { window_id, event: WindowEvent::Resized(_), .. } if window_id == main_id => {
                normal = place_now(&window).or(normal);
                #[cfg(target_os = "macos")]
                place_mac_buttons(&window, zoom);
                let max = window.is_maximized();
                if max != was_max {
                    was_max = max;
                    let _ = _webview.evaluate_script(&format!("window.fridaeMax && window.fridaeMax({max})"));
                }
                // full screen on the Mac hides the window's buttons, so the sidebar's head stops leaving room for them
                let full = window.fullscreen().is_some();
                if full != was_full {
                    was_full = full;
                    let _ = _webview.evaluate_script(&format!("window.fridaeFull && window.fridaeFull({full})"));
                }
            }
            // a reload (such as when a paired server restarts) starts a fresh page with no resize to re-send these
            Event::UserEvent(Ui::Loaded) => {
                was_max = window.is_maximized();
                was_full = window.fullscreen().is_some();
                let _ = _webview.evaluate_script(&format!(
                    "window.__fridaeMax = {was_max}; window.fridaeMax && window.fridaeMax({was_max}); \
                     window.fridaeFull ? window.fridaeFull({was_full}) : document.body && document.body.classList.toggle('win-full', {was_full})"
                ));
            }
            _ => {}
        }
    });
}

/// The Mac's menu bar: Fridae's own menu (Hide, Quit), Edit, View and Window. The Mac sends Cmd+C, Cmd+V, Cmd+X,
/// Cmd+A, Cmd+Z and Shift+Cmd+Z to the menu bar first, and the page only copies or pastes when an Edit menu item hands
/// the key on, so without this menu those keys do nothing. Each Edit and Window item has no target, so it goes to
/// whatever has the keyboard (a box in the page, the page itself, or the window). View's items change the page's text
/// size setting, through `MenuTarget`. Quit ends the app the way quitting from the Dock does (`Event::LoopDestroyed`).
#[cfg(target_os = "macos")]
fn mac_menu(proxy: tao::event_loop::EventLoopProxy<Ui>) {
    use objc2::{MainThreadMarker, MainThreadOnly, sel};
    use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem};
    use objc2_foundation::NSString;
    let Some(mtm) = MainThreadMarker::new() else { return };
    // an item: its name, what it does, and its key with Cmd (a capital letter adds Shift; "" for no key)
    let item = |title: &str, action: objc2::runtime::Sel, key: &str| {
        // SAFETY: each action is a selector AppKit's own responders answer (copy:, paste:, terminate: ...), or one
        // `MenuTarget` answers
        unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(title), Some(action), &NSString::from_str(key)) }
    };
    let menu = |title: &str, items: &[objc2::rc::Retained<NSMenuItem>]| {
        let m = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
        for i in items {
            m.addItem(i);
        }
        let top = NSMenuItem::new(mtm);
        top.setSubmenu(Some(&m));
        top
    };
    let bar = NSMenu::new(mtm);
    // the first menu is always the app's own, whatever its title says
    bar.addItem(&menu(APP, &[item(&format!("Hide {APP}"), sel!(hide:), "h"), NSMenuItem::separatorItem(mtm), item(&format!("Quit {APP}"), sel!(terminate:), "q")]));
    bar.addItem(&menu(
        "Edit",
        &[
            item("Undo", sel!(undo:), "z"),
            item("Redo", sel!(redo:), "Z"),
            NSMenuItem::separatorItem(mtm),
            item("Cut", sel!(cut:), "x"),
            item("Copy", sel!(copy:), "c"),
            item("Paste", sel!(paste:), "v"),
            item("Select All", sel!(selectAll:), "a"),
        ],
    ));
    // View: the text size, as Settings › Appearance and Cmd+= / Cmd+- / Cmd+0 in the page change it. The page
    // answers those keys itself first; the menu shows them and works when the page has not taken them.
    let target = MenuTarget::new(mtm, proxy);
    let view = [item("Zoom In", sel!(fridaeZoomIn:), "="), item("Zoom Out", sel!(fridaeZoomOut:), "-"), item("Actual Size", sel!(fridaeActualSize:), "0")];
    for i in &view {
        // SAFETY: the target is kept for as long as the app runs (below): a menu item does not keep its target
        unsafe { i.setTarget(Some(&target)) };
    }
    bar.addItem(&menu("View", &view));
    // Window: the system's own. Close has no Cmd+W: closing the window quits Fridae and stops every chat, which one
    // stray key should not do (the window's red button and Quit still close it)
    let window = menu("Window", &[item("Minimize", sel!(performMiniaturize:), "m"), item("Zoom", sel!(performZoom:), ""), NSMenuItem::separatorItem(mtm), item("Close", sel!(performClose:), "")]);
    bar.addItem(&window);
    let app = NSApplication::sharedApplication(mtm);
    app.setMainMenu(Some(&bar));
    // the system lists the open windows at the end of the Window menu, as every Mac app's does
    if let Some(list) = window.submenu() {
        app.setWindowsMenu(Some(&list));
    }
    std::mem::forget(target);
}

#[cfg(target_os = "macos")]
objc2::define_class!(
    /// What the View menu's items call: each sends its step of the text size to the event loop (`Ui::ScaleBy`),
    /// which hands it to the page.
    // SAFETY: NSObject has no subclassing requirements, and this class does not implement Drop
    #[unsafe(super(objc2::runtime::NSObject))]
    #[thread_kind = objc2::MainThreadOnly]
    #[ivars = tao::event_loop::EventLoopProxy<Ui>]
    struct MenuTarget;

    impl MenuTarget {
        #[unsafe(method(fridaeZoomIn:))]
        fn zoom_in(&self, _sender: Option<&objc2::runtime::AnyObject>) {
            let _ = objc2::DefinedClass::ivars(self).send_event(Ui::ScaleBy(10));
        }

        #[unsafe(method(fridaeZoomOut:))]
        fn zoom_out(&self, _sender: Option<&objc2::runtime::AnyObject>) {
            let _ = objc2::DefinedClass::ivars(self).send_event(Ui::ScaleBy(-10));
        }

        #[unsafe(method(fridaeActualSize:))]
        fn actual_size(&self, _sender: Option<&objc2::runtime::AnyObject>) {
            let _ = objc2::DefinedClass::ivars(self).send_event(Ui::ScaleBy(0));
        }
    }
);

#[cfg(target_os = "macos")]
impl MenuTarget {
    fn new(mtm: objc2::MainThreadMarker, proxy: tao::event_loop::EventLoopProxy<Ui>) -> objc2::rc::Retained<Self> {
        use objc2::MainThreadOnly;
        let this = Self::alloc(mtm).set_ivars(proxy);
        // SAFETY: NSObject's own init, on a freshly allocated object
        unsafe { objc2::msg_send![super(this), init] }
    }
}

/// The Mac's own close, minimise and full screen buttons, in the page's 48 px top bar: the close button 16 px from the
/// left, their middles 24 px down, all at the page's text size `z` (the setting's zoom, so they grow and shrink with
/// the page round them). Each is drawn larger by giving it a larger frame over its own size (its bounds), which also
/// makes its clickable area larger. tao's own inset is applied only when its view draws, which the page covers, so it
/// is done here; the system puts them back on some changes (a resize, the window coming to the front, leaving full
/// screen), so it is done again on those.
#[cfg(target_os = "macos")]
fn place_mac_buttons(window: &tao::window::Window, z: f64) {
    use objc2_app_kit::{NSWindow, NSWindowButton};
    use objc2_foundation::NSSize;
    use tao::platform::macos::WindowExtMacOS;
    const X: f64 = 16.0;
    const Y: f64 = 24.0;
    let ns = window.ns_window() as *const NSWindow;
    if ns.is_null() {
        return;
    }
    // SAFETY: tao's own window, alive while `window` is, and this runs on the main thread (the event loop's)
    #[allow(unused_unsafe)]
    unsafe {
        let ns = &*ns;
        let (Some(close), Some(mini), Some(zoom)) = (
            ns.standardWindowButton(NSWindowButton::CloseButton),
            ns.standardWindowButton(NSWindowButton::MiniaturizeButton),
            ns.standardWindowButton(NSWindowButton::ZoomButton),
        ) else {
            return;
        };
        let Some(bar) = close.superview().and_then(|v| v.superview()) else { return };
        // the button's own size (its bounds, kept as it was however large it is drawn), and the gap between two at 1x
        let own = close.bounds().size;
        let was = if own.width > 0.0 { close.frame().size.width / own.width } else { 1.0 };
        let gap = (mini.frame().origin.x - close.frame().origin.x) / was.max(0.01);
        // the title bar as tall as the page's top bar, so the buttons can sit in its middle
        let h = 2.0 * Y * z;
        let mut r = bar.frame();
        r.size.height = h;
        r.origin.y = ns.frame().size.height - h;
        bar.setFrame(r);
        let big = NSSize::new(own.width * z, own.height * z);
        for (i, b) in [close, mini, zoom].iter().enumerate() {
            b.setFrameSize(big);
            b.setBoundsSize(own);
            let mut o = b.frame().origin;
            o.x = (X + i as f64 * gap) * z;
            o.y = (h - big.height) / 2.0;
            b.setFrameOrigin(o);
        }
    }
}

#[cfg(target_os = "macos")]
fn disable_wk_60fps_in_prefs_with_class(
    prefs_cls: &objc2::runtime::AnyClass,
    prefs: &objc2::runtime::AnyObject,
) -> bool {
    use objc2::{
        exception, msg_send,
        runtime::{AnyObject, Bool},
        sel,
    };
    use objc2_foundation::NSString;
    use std::panic::AssertUnwindSafe;

    exception::catch(AssertUnwindSafe(|| unsafe {
        const KEY: &str = "PreferPageRenderingUpdatesNear60FPSEnabled";
        let key_sel = sel!(key);

        let has_feats: Bool = msg_send![prefs_cls, respondsToSelector: sel!(_features)];
        let has_set_feat: Bool = msg_send![prefs, respondsToSelector: sel!(_setEnabled:forFeature:)];
        if has_feats.as_bool() && has_set_feat.as_bool() {
            let list: *mut AnyObject = msg_send![prefs_cls, _features];
            if !list.is_null() {
                let count: usize = msg_send![&*list, count];
                for i in 0..count {
                    let feat: *mut AnyObject = msg_send![&*list, objectAtIndex: i];
                    if feat.is_null() {
                        continue;
                    }
                    let has_key: Bool = msg_send![&*feat, respondsToSelector: key_sel];
                    if !has_key.as_bool() {
                        continue;
                    }
                    let key: *mut NSString = msg_send![&*feat, key];
                    if !key.is_null() && (&*key).to_string() == KEY {
                        let _: () = msg_send![prefs, _setEnabled: Bool::NO, forFeature: &*feat];
                        return true;
                    }
                }
            }
        }

        let has_exp: Bool = msg_send![prefs_cls, respondsToSelector: sel!(_experimentalFeatures)];
        let has_set_exp: Bool = msg_send![prefs, respondsToSelector: sel!(_setEnabled:forExperimentalFeature:)];
        if has_exp.as_bool() && has_set_exp.as_bool() {
            let list: *mut AnyObject = msg_send![prefs_cls, _experimentalFeatures];
            if !list.is_null() {
                let count: usize = msg_send![&*list, count];
                for i in 0..count {
                    let feat: *mut AnyObject = msg_send![&*list, objectAtIndex: i];
                    if feat.is_null() {
                        continue;
                    }
                    let has_key: Bool = msg_send![&*feat, respondsToSelector: key_sel];
                    if !has_key.as_bool() {
                        continue;
                    }
                    let key: *mut NSString = msg_send![&*feat, key];
                    if !key.is_null() && (&*key).to_string() == KEY {
                        let _: () = msg_send![prefs, _setEnabled: Bool::NO, forExperimentalFeature: &*feat];
                        return true;
                    }
                }
            }
        }
        false
    }))
    .unwrap_or(false)
}

/// Disable WebKit's default 60fps rendering throttle (`PreferPageRenderingUpdatesNear60FPSEnabled`) on a
/// `WKPreferences` instance so ProMotion displays (120Hz) drive `requestAnimationFrame`, scrolling, springs,
/// and transitions at full native refresh rate. Guards every private selector with `respondsToSelector:` and
/// catches Objective-C exceptions so any macOS version lacking the feature degrades cleanly to 60Hz.
#[cfg(target_os = "macos")]
fn disable_wk_60fps_in_prefs(prefs: &objc2::runtime::AnyObject) -> bool {
    let Some(prefs_cls) = objc2::runtime::AnyClass::get(c"WKPreferences") else {
        return false;
    };
    disable_wk_60fps_in_prefs_with_class(prefs_cls, prefs)
}

/// Whether `WebViewBuilder::with_background_color` should be passed explicitly. On macOS, passing any
/// `background_color` causes `wry` to set `drawsBackground = NO`, forcing full-window alpha compositing on every
/// frame (dropping ProMotion 120Hz under blurred glass); opaque windows keep `drawsBackground = YES` and set
/// `NSWindow.backgroundColor` + `WKWebView.underPageBackgroundColor` separately.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn should_set_wry_bg_color(is_mac: bool, transparent: bool) -> bool {
    !is_mac || transparent
}

#[cfg(target_os = "macos")]
pub(crate) fn make_mac_high_refresh_config() -> Option<(objc2::rc::Retained<objc2_web_kit::WKWebViewConfiguration>, bool)> {
    use objc2::{MainThreadMarker, exception, runtime::AnyObject};
    use std::panic::AssertUnwindSafe;

    let mtm = MainThreadMarker::new()?;
    exception::catch(AssertUnwindSafe(|| unsafe {
        let cfg = objc2_web_kit::WKWebViewConfiguration::new(mtm);
        let prefs = cfg.preferences();
        let prefs_obj: &AnyObject = &*(&*prefs as *const objc2_web_kit::WKPreferences).cast::<AnyObject>();
        let ok = disable_wk_60fps_in_prefs(prefs_obj);
        Some((cfg, ok))
    }))
    .ok()
    .flatten()
}

#[cfg(target_os = "macos")]
pub(crate) fn apply_mac_opaque_backdrop(window: &Window, webview: &wry::WebView, transparent: bool) {
    use objc2::{exception, msg_send, runtime::AnyObject, sel};
    use std::panic::AssertUnwindSafe;
    use tao::platform::macos::WindowExtMacOS;
    use wry::WebViewExtMacOS;

    if transparent {
        return;
    }
    let _ = exception::catch(AssertUnwindSafe(|| unsafe {
        let color = objc2_app_kit::NSColor::colorWithSRGBRed_green_blue_alpha(12.0 / 255.0, 12.0 / 255.0, 13.0 / 255.0, 1.0);
        let ns_win_ptr = window.ns_window() as *mut objc2_app_kit::NSWindow;
        if !ns_win_ptr.is_null() {
            (*ns_win_ptr).setBackgroundColor(Some(&color));
        }
        let wv = webview.webview();
        let wv_obj: &AnyObject = &wv;
        let has_under: objc2::runtime::Bool = msg_send![wv_obj, respondsToSelector: sel!(setUnderPageBackgroundColor:)];
        if has_under.as_bool() {
            let _: () = msg_send![wv_obj, setUnderPageBackgroundColor: &*color];
        }
    }));
}

#[cfg(target_os = "macos")]
fn enable_mac_high_refresh(webview: &wry::WebView) -> bool {
    use objc2::{exception, msg_send, runtime::AnyObject};
    use std::panic::AssertUnwindSafe;
    use wry::WebViewExtMacOS;

    exception::catch(AssertUnwindSafe(|| unsafe {
        let wv = webview.webview();
        let wv_obj: &AnyObject = &wv;
        let cfg: *mut AnyObject = msg_send![wv_obj, configuration];
        if cfg.is_null() {
            return false;
        }
        let prefs: *mut AnyObject = msg_send![&*cfg, preferences];
        if prefs.is_null() {
            return false;
        }
        disable_wk_60fps_in_prefs(&*prefs)
    }))
    .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_apps_own_page_counts_as_its_origin() {
        let ours = page_origin("http://127.0.0.1:5123/?t=abc");
        assert_eq!(ours, "http://127.0.0.1:5123");
        assert_eq!(page_origin("http://127.0.0.1:5123/"), ours, "the page after its token leaves the address");
        assert_eq!(page_origin("http://127.0.0.1:5123#x"), ours);
        for other in [
            "http://127.0.0.1:51234/",
            "http://127.0.0.1:5123.evil.example/",
            "http://127.0.0.1:5123@evil.example/",
            "https://evil.example/http://127.0.0.1:5123/",
            "https://127.0.0.1:5123/",
            "about:blank",
        ] {
            assert_ne!(page_origin(other), ours, "{other}");
        }
    }

    #[test]
    fn a_kept_place_is_read_back_only_when_it_makes_sense() {
        let p = Place { x: -1200.0, y: 40.0, w: 1180.0, h: 820.0, max: true, has_pos: true };
        assert_eq!(place_from(&place_text(&p)), Some(p));
        assert_eq!(place_from(r#"{"x": 10, "y": 20, "w": 900, "h": 700}"#), Some(Place { x: 10.0, y: 20.0, w: 900.0, h: 700.0, max: false, has_pos: true }));
        let size_only = Place { x: 0.0, y: 0.0, w: 900.0, h: 700.0, max: true, has_pos: false };
        assert_eq!(place_from(&place_text(&size_only)), Some(size_only));
        for bad in ["", "not json", r#"{"x": 10, "y": 20, "w": 900}"#, r#"{"x": 10, "y": "nope", "w": 900, "h": 700}"#, r#"{"x": 10, "w": 900, "h": 700}"#, r#"{"x": 10, "y": 20, "w": 12, "h": 700}"#, r#"{"x": 1e9, "y": 20, "w": 900, "h": 700}"#] {
            assert_eq!(place_from(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_window_off_every_screen_opens_in_the_usual_place() {
        // a laptop's screen, and a second one to its left
        let screens = [(0.0, 0.0, 1512.0, 982.0), (-1920.0, -100.0, 1920.0, 1080.0)];
        let at = |x: f64, y: f64| Place { x, y, w: 1180.0, h: 820.0, max: false, has_pos: true };
        assert!(on_a_screen(&at(100.0, 50.0), &screens));
        assert!(on_a_screen(&at(-1500.0, 0.0), &screens), "on the second screen");
        assert!(on_a_screen(&at(1400.0, 50.0), &screens), "mostly off to the right, but 112 of its bar is reachable");
        assert!(!on_a_screen(&at(1450.0, 50.0), &screens), "only 62 of its bar is on the screen");
        assert!(!on_a_screen(&at(-3200.0, 0.0), &screens), "where an unplugged screen was");
        assert!(!on_a_screen(&at(100.0, 975.0), &screens), "its bar below the bottom");
        assert!(!on_a_screen(&at(100.0, -30.0), &screens), "hidden off top");
        assert!(!on_a_screen(&at(100.0, 50.0), &[]));
        // an oversized window from an unplugged large monitor clamps cleanly to the smaller display
        let huge = Place { x: 1200.0, y: 0.0, w: 2400.0, h: 1300.0, max: false, has_pos: true };
        let fitted = fit_to_screen(huge, &screens).unwrap();
        assert_eq!(fitted.w, 1512.0);
        assert!(fitted.h <= 982.0 && fitted.x >= 0.0 && fitted.y >= 0.0);
        // Wayland size-only place clamps without a position
        let wl = Place { x: 0.0, y: 0.0, w: 2400.0, h: 1300.0, max: false, has_pos: false };
        let wl_fitted = fit_to_screen(wl, &screens).unwrap();
        assert!(!wl_fitted.has_pos && wl_fitted.w == 1512.0 && wl_fitted.h <= 982.0);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_high_refresh_disables_60fps_preference() {
        use objc2::{
            AnyThread, ClassType, DefinedClass, define_class, msg_send,
            rc::Retained,
            runtime::{AnyClass, AnyObject, Bool, NSObject},
        };
        use objc2_foundation::NSString;
        use std::sync::{Mutex, OnceLock};

        assert!(AnyClass::get(c"WKPreferences").is_some(), "WKPreferences class should be registered");

        define_class!(
            #[unsafe(super(NSObject))]
            #[thread_kind = AnyThread]
            #[ivars = Retained<NSString>]
            struct FakeWkFeature;

            impl FakeWkFeature {
                #[unsafe(method(key))]
                fn key(&self) -> *const NSString {
                    Retained::as_ptr(self.ivars())
                }
            }
        );

        impl FakeWkFeature {
            fn new(key: &str) -> Retained<Self> {
                let this = Self::alloc().set_ivars(NSString::from_str(key));
                unsafe { msg_send![super(this), init] }
            }
        }

        define_class!(
            #[unsafe(super(NSObject))]
            #[thread_kind = AnyThread]
            #[ivars = Vec<Retained<FakeWkFeature>>]
            struct FakeWkArray;

            impl FakeWkArray {
                #[unsafe(method(count))]
                fn count(&self) -> usize {
                    self.ivars().len()
                }

                #[unsafe(method(objectAtIndex:))]
                fn object_at_index(&self, idx: usize) -> *const AnyObject {
                    Retained::as_ptr(&self.ivars()[idx]).cast::<AnyObject>()
                }
            }
        );

        impl FakeWkArray {
            fn leaked_raw(keys: &[&str]) -> *const AnyObject {
                let items = keys.iter().map(|k| FakeWkFeature::new(k)).collect::<Vec<_>>();
                let this = Self::alloc().set_ivars(items);
                let arr: Retained<Self> = unsafe { msg_send![super(this), init] };
                Retained::into_raw(arr).cast::<AnyObject>()
            }
        }

        fn key_of(feat: &AnyObject) -> String {
            unsafe {
                let key: *const NSString = msg_send![feat, key];
                assert!(!key.is_null());
                (&*key).to_string()
            }
        }

        static FEAT_ARR: OnceLock<usize> = OnceLock::new();
        static EXP_ARR: OnceLock<usize> = OnceLock::new();

        define_class!(
            #[unsafe(super(NSObject))]
            #[thread_kind = AnyThread]
            #[ivars = Mutex<Option<(bool, String)>>]
            struct FakeWkPrefsFeatures;

            impl FakeWkPrefsFeatures {
                #[unsafe(method(_features))]
                fn features() -> *const AnyObject {
                    *FEAT_ARR.get_or_init(|| {
                        FakeWkArray::leaked_raw(&["OtherFeature", "PreferPageRenderingUpdatesNear60FPSEnabled"])
                            as usize
                    }) as *const AnyObject
                }

                #[unsafe(method(_setEnabled:forFeature:))]
                fn set_enabled_for_feature(&self, enabled: Bool, feature: &AnyObject) {
                    *self.ivars().lock().unwrap() = Some((enabled.as_bool(), key_of(feature)));
                }
            }
        );

        define_class!(
            #[unsafe(super(NSObject))]
            #[thread_kind = AnyThread]
            #[ivars = Mutex<Option<(bool, String)>>]
            struct FakeWkPrefsExperimental;

            impl FakeWkPrefsExperimental {
                #[unsafe(method(_experimentalFeatures))]
                fn experimental_features() -> *const AnyObject {
                    *EXP_ARR.get_or_init(|| {
                        FakeWkArray::leaked_raw(&["OtherExperimental", "PreferPageRenderingUpdatesNear60FPSEnabled"])
                            as usize
                    }) as *const AnyObject
                }

                #[unsafe(method(_setEnabled:forExperimentalFeature:))]
                fn set_enabled_for_experimental_feature(&self, enabled: Bool, feature: &AnyObject) {
                    *self.ivars().lock().unwrap() = Some((enabled.as_bool(), key_of(feature)));
                }
            }
        );

        define_class!(
            #[unsafe(super(NSObject))]
            #[thread_kind = AnyThread]
            struct FakeWkPrefsUnsupported;
        );

        let feats_prefs: Retained<FakeWkPrefsFeatures> = {
            let this = FakeWkPrefsFeatures::alloc().set_ivars(Mutex::new(None));
            unsafe { msg_send![super(this), init] }
        };
        let feats_obj = unsafe { &*(Retained::as_ptr(&feats_prefs).cast::<AnyObject>()) };
        assert!(disable_wk_60fps_in_prefs_with_class(FakeWkPrefsFeatures::class(), feats_obj));
        assert_eq!(
            *feats_prefs.ivars().lock().unwrap(),
            Some((false, "PreferPageRenderingUpdatesNear60FPSEnabled".to_string()))
        );

        let exp_prefs: Retained<FakeWkPrefsExperimental> = {
            let this = FakeWkPrefsExperimental::alloc().set_ivars(Mutex::new(None));
            unsafe { msg_send![super(this), init] }
        };
        let exp_obj = unsafe { &*(Retained::as_ptr(&exp_prefs).cast::<AnyObject>()) };
        assert!(disable_wk_60fps_in_prefs_with_class(
            FakeWkPrefsExperimental::class(),
            exp_obj
        ));
        assert_eq!(
            *exp_prefs.ivars().lock().unwrap(),
            Some((false, "PreferPageRenderingUpdatesNear60FPSEnabled".to_string()))
        );

        let unsup_prefs: Retained<FakeWkPrefsUnsupported> =
            unsafe { msg_send![FakeWkPrefsUnsupported::class(), new] };
        let unsup_obj = unsafe { &*(Retained::as_ptr(&unsup_prefs).cast::<AnyObject>()) };
        assert!(!disable_wk_60fps_in_prefs_with_class(
            FakeWkPrefsUnsupported::class(),
            unsup_obj
        ));
    }

    #[test]
    fn mac_opaque_window_keeps_draws_background_and_preinit_config_handles_main_thread() {
        assert!(!should_set_wry_bg_color(true, false));
        assert!(should_set_wry_bg_color(true, true));
        assert!(should_set_wry_bg_color(false, false));
        assert!(should_set_wry_bg_color(false, true));
        // On non-main cargo test threads MainThreadMarker::new() is None, so make_mac_high_refresh_config
        // degrades cleanly to None without panicking.
        #[cfg(target_os = "macos")]
        {
            if objc2::MainThreadMarker::new().is_none() {
                assert!(make_mac_high_refresh_config().is_none());
            } else {
                let (_cfg, ok) = make_mac_high_refresh_config().expect("pre-init WKWebViewConfiguration on main thread");
                assert!(ok, "WKPreferences should disable 60fps cap before WKWebView creation");
            }
        }
    }
}
