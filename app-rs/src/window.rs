//! The app's window (the `window` feature): the page in a native web view, its own top bar's presses, and the
//! event loop. Without the feature the app is only ever headless (headless.rs).
use super::*;

use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::{Icon, ResizeDirection, Theme, WindowBuilder},
};
use wry::{WebContext, WebViewBuilder};

/* What reaches the event loop from elsewhere: the end (a developer's timer), or a press on the window's own bar,
   which the page draws on Windows in place of the system's title bar (`window.ipc.postMessage("win:...")`). */
enum Ui {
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

/// Match the title bar to the page (Windows 11).
#[cfg(windows)]
fn dark_caption(hwnd: isize) {
    #[link(name = "dwmapi", kind = "raw-dylib")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(hwnd: isize, attr: u32, value: *const core::ffi::c_void, size: u32) -> i32;
    }
    let on: i32 = 1;
    let color: u32 = 0x000D_0C0C; // BGR of #0c0c0d
    unsafe {
        for attr in [20, 19] {
            DwmSetWindowAttribute(hwnd, attr, (&raw const on).cast(), 4);
        }
        DwmSetWindowAttribute(hwnd, 35, (&raw const color).cast(), 4);
    }
}

/// Show the page at `url` in the window until it is closed.
pub fn run(url: String) {
    let event_loop = EventLoopBuilder::<Ui>::with_user_event().build();
    let icon = window_icon();
    let builder = WindowBuilder::new()
        .with_title(APP)
        .with_inner_size(LogicalSize::new(1180.0, 820.0))
        .with_min_inner_size(LogicalSize::new(520.0, 480.0))
        .with_theme(Some(Theme::Dark))
        .with_window_icon(icon);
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
    let window = builder.build(&event_loop).expect("could not create the window");
    #[cfg(windows)]
    {
        use tao::platform::windows::WindowExtWindows;
        dark_caption(window.hwnd() as isize);
    }
    let data = if paths::packaged() { PATHS.home.join("webview") } else { paths::work("webview") };
    let mut context = WebContext::new(Some(data));
    let builder = WebViewBuilder::new_with_web_context(&mut context).with_background_color((12, 12, 13, 255)).with_url(&url);
    // every system: the page's messages to the window (its bar's buttons, the text-size zoom). Linux keeps the system's
    // own title bar (GTK draws it), so no __fridaeFrame there and the page draws no bar of its own.
    let builder = {
        let proxy = event_loop.create_proxy();
        // __fridaeZoom: this window zooms the page for the text-size setting (ui/index.html, setScale)
        let frame = if cfg!(windows) {
            "window.__fridaeFrame = true; window.__fridaeZoom = true;"
        } else if cfg!(target_os = "macos") {
            "window.__fridaeFrame = 'mac'; window.__fridaeZoom = true;"
        } else {
            "window.__fridaeZoom = true;"
        };
        builder
            .with_initialization_script(frame)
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
    let mut was_max = false;
    let mut was_full = false;
    // the page's text size, which the Mac's window buttons follow
    #[cfg_attr(not(target_os = "macos"), allow(unused_assignments, unused_variables))]
    let mut zoom = 1.0f64;
    #[cfg(target_os = "macos")]
    place_mac_buttons(&window, zoom);
    // closing has been done (every agent stopped): never twice
    let mut closed = false;
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } | Event::UserEvent(Ui::Quit | Ui::Close) => {
                // no other computer is served while the app goes (nor a handshake signed with a key about to be gone)
                crate::remote_host::stop_for_exit();
                agents::shut_down();
                closed = true;
                *control_flow = ControlFlow::Exit;
            }
            // the app ended another way: on Windows the user signing out or the computer shutting down (tao sends
            // this on WM_ENDSESSION and ends the process right after it), on a Mac quitting from the Dock. Closed as
            // quitting does, here and now
            Event::LoopDestroyed if !closed => {
                closed = true;
                crate::remote_host::stop_for_exit();
                agents::shut_down();
            }
            // the Mac's menu bar, once the app has started (before then it has no application to hang it on)
            #[cfg(target_os = "macos")]
            Event::NewEvents(tao::event::StartCause::Init) => mac_menu(),
            Event::UserEvent(Ui::Drag) => {
                let _ = window.drag_window();
            }
            Event::UserEvent(Ui::Full) => {
                let full = window.fullscreen().is_some();
                window.set_fullscreen(if full { None } else { Some(tao::window::Fullscreen::Borderless(None)) });
            }
            Event::UserEvent(Ui::Zoom(z)) => {
                let _ = _webview.zoom(z);
                zoom = z;
                #[cfg(target_os = "macos")]
                place_mac_buttons(&window, zoom);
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

/// The Mac's menu bar: Fridae's own menu (Hide, Quit) and Edit. The Mac sends Cmd+C, Cmd+V, Cmd+X, Cmd+A, Cmd+Z and
/// Shift+Cmd+Z to the menu bar first, and the page only copies or pastes when an Edit menu item hands the key on, so
/// without this menu those keys do nothing. Each item has no target, so it goes to whatever has the keyboard (a box in
/// the page, or the page itself). Quit ends the app the way quitting from the Dock does (`Event::LoopDestroyed`).
#[cfg(target_os = "macos")]
fn mac_menu() {
    use objc2::{MainThreadMarker, MainThreadOnly, sel};
    use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem};
    use objc2_foundation::NSString;
    let Some(mtm) = MainThreadMarker::new() else { return };
    // an item: its name, what it does, and its key with Cmd (a capital letter adds Shift)
    let item = |title: &str, action: objc2::runtime::Sel, key: &str| {
        // SAFETY: each action is a selector AppKit's own responders answer (copy:, paste:, terminate: ...)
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
    NSApplication::sharedApplication(mtm).setMainMenu(Some(&bar));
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
