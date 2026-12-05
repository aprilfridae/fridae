//! The app's window (the `window` feature): the page in a native web view, its own top bar's presses, and the
//! event loop. Without the feature the app is only ever headless (headless.rs).
use super::*;

use tao::{
    dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize},
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::{Icon, ResizeDirection, Theme, Window, WindowBuilder},
};
use wry::{WebContext, WebViewBuilder};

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
    let builder = WebViewBuilder::new_with_web_context(&mut context)
        .with_transparent(transparent)
        .with_background_color(bg)
        .with_url(&url);
    // every system: the page's messages to the window (its bar's buttons, the text-size zoom). Linux keeps the system's
    // own title bar (GTK draws it), so no __fridaeFrame there and the page draws no bar of its own.
    let builder = {
        let proxy = event_loop.create_proxy();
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
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } | Event::UserEvent(Ui::Close) => {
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
            Event::WindowEvent { event: WindowEvent::Moved(_), .. } => normal = place_now(&window).or(normal),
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
            Event::WindowEvent { event: WindowEvent::Focused(on), .. } => {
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
            Event::WindowEvent { event: WindowEvent::Resized(_), .. } => {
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
