//! Native macOS Notch / Dynamic Island floating overlay panel (`NSPanel` subclass + transparent `WKWebView`).
//!
//! - Subclassed `NSPanel` with `canBecomeKeyWindow = false` and `canBecomeMainWindow = false`
//! - Style mask: `Borderless | NonactivatingPanel`
//! - Level: `NSStatusWindowLevel + 1`
//! - Collection behavior: `CanJoinAllSpaces | FullScreenAuxiliary | Stationary | IgnoresCycle`
//! - Detects physical notch via `NSScreen` (`safeAreaInsets`, `auxiliaryTopLeftArea`, `auxiliaryTopRightArea`),
//!   preferring the notched display (or primary display `screens[0]`, never `mainScreen`) so the Island never
//!   jumps monitors when app focus changes.
//! - Uses `ignoresMouseEvents = true` when idle/collapsed and non-blocking frame updates so it never steals focus.

#![cfg(all(feature = "window", target_os = "macos"))]

use objc2::{
    MainThreadMarker, MainThreadOnly, define_class, exception, msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool},
    sel,
};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSPanel, NSScreen, NSStatusWindowLevel, NSView,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{NSEdgeInsets, NSPoint, NSRect, NSSize};
use serde_json::{Value, json};
use std::{
    ffi::c_void,
    panic::AssertUnwindSafe,
    ptr::NonNull,
    sync::{Mutex, OnceLock},
};
use wry::{
    WebContext, WebView, WebViewBuilder, WebViewBuilderExtMacos,
    dpi::{LogicalPosition, LogicalSize},
    raw_window_handle::{AppKitWindowHandle, HandleError, HasWindowHandle, RawWindowHandle, WindowHandle},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NotchGeometry {
    pub screen_x: f64,
    pub screen_y: f64,
    pub screen_w: f64,
    pub screen_h: f64,
    pub notch_w: f64,
    pub notch_h: f64,
    pub has_notch: bool,
    pub scale: f64,
}

impl Default for NotchGeometry {
    fn default() -> Self {
        Self {
            screen_x: 0.0,
            screen_y: 0.0,
            screen_w: 1440.0,
            screen_h: 900.0,
            notch_w: 0.0,
            notch_h: 0.0,
            has_notch: false,
            scale: 2.0,
        }
    }
}

static LAST_NOTCH: OnceLock<Mutex<NotchGeometry>> = OnceLock::new();

fn cache_notch(g: NotchGeometry) {
    let m = LAST_NOTCH.get_or_init(|| Mutex::new(NotchGeometry::default()));
    *m.lock().unwrap_or_else(|e| e.into_inner()) = g;
}

pub fn notch_geometry_json() -> Value {
    let g = LAST_NOTCH
        .get()
        .and_then(|m| m.lock().ok().map(|g| *g))
        .unwrap_or_default();
    json!({
        "has_notch": g.has_notch,
        "notch_w": g.notch_w,
        "notch_h": g.notch_h,
        "screen_w": g.screen_w,
        "screen_h": g.screen_h,
        "scale": g.scale,
    })
}

define_class!(
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ()]
    #[name = "FridaeIslandPanel"]
    struct FridaeIslandPanel;

    impl FridaeIslandPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> Bool {
            Bool::NO
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main_window(&self) -> Bool {
            Bool::NO
        }
    }
);

impl FridaeIslandPanel {
    fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
        let this = Self::alloc(mtm).set_ivars(());
        let panel: Retained<Self> = unsafe {
            msg_send![
                super(this),
                initWithContentRect: frame,
                styleMask: style,
                backing: NSBackingStoreType::Buffered,
                defer: false
            ]
        };
        panel.setLevel(NSStatusWindowLevel + 1);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        panel.setHidesOnDeactivate(false);
        panel.setOpaque(false);
        panel.setHasShadow(false);
        panel.setMovable(false);
        let clear = NSColor::clearColor();
        panel.setBackgroundColor(Some(&clear));
        panel.setIgnoresMouseEvents(true);
        unsafe { panel.setReleasedWhenClosed(false) };
        panel
    }
}

struct NsViewHandle {
    ptr: NonNull<c_void>,
}

impl HasWindowHandle for NsViewHandle {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let h = AppKitWindowHandle::new(self.ptr);
        let raw = RawWindowHandle::AppKit(h);
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

fn screen_notch_info(screen: &NSScreen) -> NotchGeometry {
    let frame = screen.frame();
    let scale = screen.backingScaleFactor().max(1.0);
    let mut has_notch = false;
    let mut notch_w = 0.0f64;
    let mut notch_h = 0.0f64;

    let _ = exception::catch(AssertUnwindSafe(|| unsafe {
        let obj: &AnyObject = &*(screen as *const NSScreen).cast::<AnyObject>();
        let has_safe: Bool = msg_send![obj, respondsToSelector: sel!(safeAreaInsets)];
        if has_safe.as_bool() {
            let insets: NSEdgeInsets = msg_send![obj, safeAreaInsets];
            if insets.top > 0.0 {
                has_notch = true;
                notch_h = insets.top;
                let has_aux_l: Bool = msg_send![obj, respondsToSelector: sel!(auxiliaryTopLeftArea)];
                let has_aux_r: Bool = msg_send![obj, respondsToSelector: sel!(auxiliaryTopRightArea)];
                if has_aux_l.as_bool() && has_aux_r.as_bool() {
                    let left: NSRect = msg_send![obj, auxiliaryTopLeftArea];
                    let right: NSRect = msg_send![obj, auxiliaryTopRightArea];
                    if left.size.width > 0.0 && right.size.width > 0.0 {
                        let gap = frame.size.width - left.size.width - right.size.width;
                        if gap > 40.0 && gap < frame.size.width * 0.5 {
                            notch_w = gap;
                        }
                    }
                }
                if notch_w <= 0.0 {
                    notch_w = 188.0;
                }
            }
        }
    }));

    NotchGeometry {
        screen_x: frame.origin.x,
        screen_y: frame.origin.y,
        screen_w: frame.size.width,
        screen_h: frame.size.height,
        notch_w,
        notch_h,
        has_notch,
        scale,
    }
}

/// Detect physical notch geometry, preferring the notched display or primary screen (`screens[0]`)
/// rather than `mainScreen` so the Island never jumps monitors on window focus changes.
pub fn detect_notch_geometry(mtm: MainThreadMarker) -> NotchGeometry {
    let screens = NSScreen::screens(mtm);
    let count = screens.count();
    let mut primary: Option<NotchGeometry> = None;
    for i in 0..count {
        let sc = screens.objectAtIndex(i);
        let g = screen_notch_info(&sc);
        if i == 0 {
            primary = Some(g);
        }
        if g.has_notch {
            cache_notch(g);
            return g;
        }
    }
    let chosen = primary.unwrap_or_default();
    cache_notch(chosen);
    chosen
}

/// Compute panel `(width, height)` in macOS points for the current Island state.
/// Always reserves the full physical notch height (`safeAreaInsets.top`, min 34pt when notched) above content
/// so zero text or controls ever render behind the MacBook camera housing.
fn panel_size_for(visual_state: &str, expanded: bool, geom: &NotchGeometry) -> (f64, f64) {
    let top_safe = if geom.has_notch { geom.notch_h.max(34.0) } else { 0.0 };
    let min_w = if geom.has_notch { (geom.notch_w + 168.0).max(360.0) } else { 340.0 };
    let (w, h) = match (visual_state, expanded) {
        ("idle", _) => (
            if geom.has_notch { geom.notch_w.max(180.0) } else { 220.0 },
            if geom.has_notch { top_safe } else { 36.0 },
        ),
        ("background", true) => (428.0f64.max(min_w), top_safe + 264.0),
        ("background", false) => (408.0f64.max(min_w), top_safe + 64.0),
        ("interactive", _) => (464.0f64.max(min_w), top_safe + 80.0),
        ("alert", _) => (420.0f64.max(min_w), top_safe + 76.0),
        _ => (420.0f64.max(min_w), top_safe + 76.0),
    };
    (w.min(geom.screen_w - 24.0), h.min(geom.screen_h - 48.0))
}

fn panel_frame(geom: &NotchGeometry, w: f64, h: f64) -> NSRect {
    let x = geom.screen_x + (geom.screen_w - w) / 2.0;
    // AppKit origin is bottom-left: flush against top edge on notched displays, 8pt inset on non-notched displays.
    let top_margin = if geom.has_notch { 0.0 } else { 8.0 };
    let y = geom.screen_y + geom.screen_h - h - top_margin;
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

pub struct MacIslandOverlay {
    panel: Retained<FridaeIslandPanel>,
    webview: WebView,
    visible: bool,
    last_frame: NSRect,
}

impl MacIslandOverlay {
    pub fn new(url: &str, ctx: &mut WebContext) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let geom = detect_notch_geometry(mtm);
        let (w, h) = panel_size_for("idle", false, &geom);
        let frame = panel_frame(&geom, w, h);
        let panel = FridaeIslandPanel::new(mtm, frame);
        let content_view: Retained<NSView> = panel.contentView()?;
        let view_ptr = NonNull::new(Retained::as_ptr(&content_view) as *mut c_void)?;
        let handle = NsViewHandle { ptr: view_ptr };

        let sep = if url.contains('?') { '&' } else { '?' };
        let full_url = format!(
            "{url}{sep}has_notch={}&notch_h={}&notch_w={}",
            if geom.has_notch { 1 } else { 0 },
            geom.notch_h.round() as i32,
            geom.notch_w.round() as i32,
        );

        let webview = WebViewBuilder::new_with_web_context(ctx)
            .with_transparent(true)
            .with_background_color((0, 0, 0, 0))
            .with_background_throttling(wry::BackgroundThrottlingPolicy::Disabled)
            .with_bounds(wry::Rect {
                position: LogicalPosition::new(0.0, 0.0).into(),
                size: LogicalSize::new(w, h).into(),
            })
            .with_url(&full_url)
            .build_as_child(&handle)
            .ok()?;

        Some(Self {
            panel,
            webview,
            visible: false,
            last_frame: frame,
        })
    }

    pub fn sync(&mut self, show: bool, expanded: bool, interactive_mouse: bool, visual_state: &str) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let geom = detect_notch_geometry(mtm);
        let (w, h) = panel_size_for(visual_state, expanded, &geom);
        let target = panel_frame(&geom, w, h);

        let moved = (target.origin.x - self.last_frame.origin.x).abs() > 0.5
            || (target.origin.y - self.last_frame.origin.y).abs() > 0.5
            || (target.size.width - self.last_frame.size.width).abs() > 0.5
            || (target.size.height - self.last_frame.size.height).abs() > 0.5;

        if moved {
            self.last_frame = target;
            // Non-blocking frame update (never activates or blocks the run loop)
            self.panel.setFrame_display_animate(target, true, false);
            let _ = self.webview.set_bounds(wry::Rect {
                position: LogicalPosition::new(0.0, 0.0).into(),
                size: LogicalSize::new(w, h).into(),
            });
        }

        if !show {
            self.panel.setIgnoresMouseEvents(true);
            if self.visible {
                self.panel.orderOut(None);
                self.visible = false;
            }
            return;
        }

        self.panel.setIgnoresMouseEvents(!interactive_mouse);
        if !self.visible {
            self.panel.orderFrontRegardless();
            self.visible = true;
        }
    }
}
