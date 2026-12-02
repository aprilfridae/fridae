//! System tray / menu-bar icon for background mode (`Settings -> General`).
//! Runs on the window event-loop thread, with menu items to open the window (`Ui::Front`) or quit (`Ui::Quit`).

use tao::event_loop::EventLoopProxy;

use crate::window::Ui;

pub struct Tray {
    #[allow(dead_code)]
    proxy: EventLoopProxy<Ui>,
    inner: Option<imp::Handle>,
}

impl Tray {
    pub fn new(proxy: EventLoopProxy<Ui>) -> Self {
        Self { proxy, inner: None }
    }

    pub fn active(&self) -> bool {
        self.inner.is_some()
    }

    pub fn sync(&mut self, on: bool) -> bool {
        if on {
            if self.inner.is_none() {
                self.inner = imp::mount(self.proxy.clone());
            }
        } else {
            self.inner = None;
        }
        self.inner.is_some()
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::ptr::NonNull;

    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, NSObject, Sel};
    use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
    use objc2_app_kit::{NSMenu, NSMenuItem};
    use objc2_foundation::{MainThreadMarker, NSSize, NSString};
    use tao::event_loop::EventLoopProxy;

    use crate::window::Ui;

    const ICON_PNG: &[u8] = include_bytes!("../../ui/fridae-icon.png");

    pub struct Handle {
        item: Retained<AnyObject>,
        _menu: Retained<NSMenu>,
        _target: Retained<TrayTarget>,
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe {
                let Some(cls) = AnyClass::get(c"NSStatusBar") else {
                    return;
                };
                let bar: Retained<AnyObject> = msg_send![cls, systemStatusBar];
                let _: () = msg_send![&*bar, removeStatusItem: &*self.item];
            }
        }
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[ivars = EventLoopProxy<Ui>]
        struct TrayTarget;

        impl TrayTarget {
            #[unsafe(method(openWindow:))]
            fn open_window(&self, _sender: Option<&AnyObject>) {
                let _ = self.ivars().send_event(Ui::Front);
            }

            #[unsafe(method(quitApp:))]
            fn quit_app(&self, _sender: Option<&AnyObject>) {
                let _ = self.ivars().send_event(Ui::Quit);
            }
        }
    );

    impl TrayTarget {
        fn new(mtm: MainThreadMarker, proxy: EventLoopProxy<Ui>) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(proxy);
            unsafe { msg_send![super(this), init] }
        }
    }

    fn menu_item(mtm: MainThreadMarker, target: &TrayTarget, title: &str, action: Sel) -> Retained<NSMenuItem> {
        let t = NSString::from_str(title);
        let k = NSString::from_str("");
        unsafe {
            let item = NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &t, Some(action), &k);
            item.setTarget(Some(target));
            item
        }
    }

    fn make_icon() -> Option<Retained<AnyObject>> {
        let data_cls = AnyClass::get(c"NSData")?;
        let img_cls = AnyClass::get(c"NSImage")?;
        unsafe {
            let bytes = ICON_PNG.as_ptr().cast::<std::ffi::c_void>();
            let raw_data: *mut AnyObject = msg_send![data_cls, dataWithBytes: bytes, length: ICON_PNG.len()];
            let data = NonNull::new(raw_data).and_then(|p| Retained::retain(p.as_ptr()))?;
            let alloc: *mut AnyObject = msg_send![img_cls, alloc];
            let raw: *mut AnyObject = msg_send![alloc, initWithData: &*data];
            let img = NonNull::new(raw).and_then(|p| Retained::from_raw(p.as_ptr()))?;
            let _: () = msg_send![&*img, setSize: NSSize::new(18.0, 18.0)];
            let _: () = msg_send![&*img, setTemplate: true];
            Some(img)
        }
    }

    pub fn mount(proxy: EventLoopProxy<Ui>) -> Option<Handle> {
        let mtm = MainThreadMarker::new()?;
        let bar_cls = AnyClass::get(c"NSStatusBar")?;
        unsafe {
            let bar: Retained<AnyObject> = msg_send![bar_cls, systemStatusBar];
            // NSVariableStatusItemLength = -1.0
            let raw_item: *mut AnyObject = msg_send![&*bar, statusItemWithLength: -1.0_f64];
            let item = NonNull::new(raw_item).and_then(|p| Retained::retain(p.as_ptr()))?;
            let button: Option<Retained<AnyObject>> = msg_send![&*item, button];
            if let Some(btn) = button {
                if let Some(img) = make_icon() {
                    let _: () = msg_send![&*btn, setImage: &*img];
                } else {
                    let fallback = NSString::from_str("Fridae");
                    let _: () = msg_send![&*btn, setTitle: &*fallback];
                }
                let tip = NSString::from_str("Fridae");
                let _: () = msg_send![&*btn, setToolTip: &*tip];
            }

            let target = TrayTarget::new(mtm, proxy);
            let menu = NSMenu::new(mtm);
            let open_item = menu_item(mtm, &target, "Open Fridae", sel!(openWindow:));
            let sep = NSMenuItem::separatorItem(mtm);
            let quit_item = menu_item(mtm, &target, "Quit Fridae", sel!(quitApp:));
            menu.addItem(&open_item);
            menu.addItem(&sep);
            menu.addItem(&quit_item);
            let _: () = msg_send![&*item, setMenu: &*menu];
            Some(Handle { item, _menu: menu, _target: target })
        }
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::ptr::null_mut;

    use tao::event_loop::EventLoopProxy;

    use crate::window::Ui;

    const ICO_BYTES: &[u8] = include_bytes!("../../ui/fridae.ico");

    const WM_APP: u32 = 0x8000;
    const WM_TRAY: u32 = WM_APP + 42;
    const WM_DESTROY: u32 = 0x0002;
    const WM_COMMAND: u32 = 0x0111;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_LBUTTONDBLCLK: u32 = 0x0203;
    const WM_RBUTTONUP: u32 = 0x0205;
    const WM_CONTEXTMENU: u32 = 0x007B;

    const NIM_ADD: u32 = 0x0000_0000;
    const NIM_DELETE: u32 = 0x0000_0002;
    const NIM_SETVERSION: u32 = 0x0000_0004;
    const NOTIFYICON_VERSION_4: u32 = 4;
    const NIF_MESSAGE: u32 = 0x0000_0001;
    const NIF_ICON: u32 = 0x0000_0002;
    const NIF_TIP: u32 = 0x0000_0004;

    const MF_STRING: u32 = 0x0000_0000;
    const MF_SEPARATOR: u32 = 0x0000_0800;
    const TPM_RIGHTBUTTON: u32 = 0x0002;
    const TPM_BOTTOMALIGN: u32 = 0x0020;

    const ID_OPEN: usize = 1001;
    const ID_QUIT: usize = 1002;
    const GWLP_USERDATA: i32 = -21;

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct WndClassW {
        style: u32,
        lpfn_wnd_proc: Option<unsafe extern "system" fn(isize, u32, usize, isize) -> isize>,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: isize,
        h_icon: isize,
        h_cursor: isize,
        hbr_background: isize,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
    }

    #[repr(C)]
    struct NotifyIconDataW {
        cb_size: u32,
        hwnd: isize,
        u_id: u32,
        u_flags: u32,
        u_callback_message: u32,
        h_icon: isize,
        sz_tip: [u16; 128],
        dw_state: u32,
        dw_state_mask: u32,
        sz_info: [u16; 256],
        u_version_or_timeout: u32,
        sz_info_title: [u16; 64],
        dw_info_flags: u32,
        guid_item: [u8; 16],
        h_balloon_icon: isize,
    }

    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> isize;
    }

    #[link(name = "user32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn RegisterClassW(lp_wnd_class: *const WndClassW) -> u16;
        fn UnregisterClassW(lp_class_name: *const u16, h_instance: isize) -> i32;
        fn CreateWindowExW(
            dw_ex_style: u32,
            lp_class_name: *const u16,
            lp_window_name: *const u16,
            dw_style: u32,
            x: i32,
            y: i32,
            n_width: i32,
            n_height: i32,
            hwnd_parent: isize,
            h_menu: isize,
            h_instance: isize,
            lp_param: *mut c_void,
        ) -> isize;
        fn DestroyWindow(hwnd: isize) -> i32;
        fn DefWindowProcW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
        fn GetWindowLongPtrW(hwnd: isize, n_index: i32) -> isize;
        fn SetWindowLongPtrW(hwnd: isize, n_index: i32, dw_new_long: isize) -> isize;
        fn CreatePopupMenu() -> isize;
        fn AppendMenuW(h_menu: isize, u_flags: u32, u_id_new_item: usize, lp_new_item: *const u16) -> i32;
        fn DestroyMenu(h_menu: isize) -> i32;
        fn TrackPopupMenuEx(h_menu: isize, u_flags: u32, x: i32, y: i32, hwnd: isize, lptpm: *const c_void) -> i32;
        fn SetForegroundWindow(hwnd: isize) -> i32;
        fn GetCursorPos(lp_point: *mut Point) -> i32;
        fn CreateIconFromResourceEx(
            presbits: *const u8,
            dw_res_size: u32,
            f_icon: i32,
            dw_ver: u32,
            cx_desired: i32,
            cy_desired: i32,
            flags: u32,
        ) -> isize;
        fn DestroyIcon(h_icon: isize) -> i32;
        fn RegisterWindowMessageW(lp_string: *const u16) -> u32;
    }

    #[link(name = "shell32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn Shell_NotifyIconW(dw_message: u32, lp_data: *mut NotifyIconDataW) -> i32;
    }

    struct State {
        proxy: EventLoopProxy<Ui>,
        taskbar_msg: u32,
        icon: isize,
    }

    pub struct Handle {
        hwnd: isize,
        icon: isize,
        hinst: isize,
        state: *mut State,
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe {
                let mut nid = make_nid(self.hwnd, self.icon);
                let _ = Shell_NotifyIconW(NIM_DELETE, &mut nid);
                let _ = DestroyWindow(self.hwnd);
                if self.icon != 0 {
                    let _ = DestroyIcon(self.icon);
                }
                let cls = wide("FridaeTrayWindow");
                let _ = UnregisterClassW(cls.as_ptr(), self.hinst);
                drop(Box::from_raw(self.state));
            }
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn make_nid(hwnd: isize, icon: isize) -> NotifyIconDataW {
        let mut nid: NotifyIconDataW = unsafe { zeroed() };
        nid.cb_size = size_of::<NotifyIconDataW>() as u32;
        nid.hwnd = hwnd;
        nid.u_id = 1;
        nid.u_flags = NIF_MESSAGE | NIF_TIP | if icon != 0 { NIF_ICON } else { 0 };
        nid.u_callback_message = WM_TRAY;
        nid.h_icon = icon;
        for (dst, src) in nid.sz_tip.iter_mut().zip("Fridae".encode_utf16()) {
            *dst = src;
        }
        nid
    }

    /// Pick the crispest 16-32px PNG/DIB directory entry inside `ICO_BYTES` and load an `HICON`.
    fn load_icon() -> isize {
        if ICO_BYTES.len() < 6 {
            return 0;
        }
        let count = u16::from_le_bytes([ICO_BYTES[4], ICO_BYTES[5]]) as usize;
        let mut best: Option<(u32, u32)> = None;
        for i in 0..count {
            let off = 6 + i * 16;
            if off + 16 > ICO_BYTES.len() {
                break;
            }
            let w = match ICO_BYTES[off] {
                0 => 256,
                n => n as i32,
            };
            let size = u32::from_le_bytes(ICO_BYTES[off + 8..off + 12].try_into().unwrap_or([0; 4]));
            let img_off = u32::from_le_bytes(ICO_BYTES[off + 12..off + 16].try_into().unwrap_or([0; 4]));
            if (img_off as usize).saturating_add(size as usize) > ICO_BYTES.len() {
                continue;
            }
            if best.is_none() || (w >= 16 && w <= 48) {
                best = Some((img_off, size));
                if w == 32 {
                    break;
                }
            }
        }
        let Some((off, size)) = best else {
            return 0;
        };
        unsafe { CreateIconFromResourceEx(ICO_BYTES[off as usize..].as_ptr(), size, 1, 0x0003_0000, 32, 32, 0) }
    }

    unsafe fn show_menu(hwnd: isize) {
        unsafe {
            let menu = CreatePopupMenu();
            if menu == 0 {
                return;
            }
            let open_w = wide("Open Fridae");
            let quit_w = wide("Quit Fridae");
            let _ = AppendMenuW(menu, MF_STRING, ID_OPEN, open_w.as_ptr());
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, null_mut());
            let _ = AppendMenuW(menu, MF_STRING, ID_QUIT, quit_w.as_ptr());
            let mut pt = Point { x: 0, y: 0 };
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(hwnd);
            let _ = TrackPopupMenuEx(menu, TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, pt.x, pt.y, hwnd, null_mut());
            let _ = DestroyMenu(menu);
        }
    }

    unsafe extern "system" fn wnd_proc(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize {
        unsafe {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State;
            if !ptr.is_null() {
                let st = &*ptr;
                if msg == st.taskbar_msg && st.taskbar_msg != 0 {
                    let mut nid = make_nid(hwnd, st.icon);
                    if Shell_NotifyIconW(NIM_ADD, &mut nid) != 0 {
                        nid.u_version_or_timeout = NOTIFYICON_VERSION_4;
                        let _ = Shell_NotifyIconW(NIM_SETVERSION, &mut nid);
                    }
                    return 0;
                }
                match msg {
                    WM_TRAY => {
                        let ev = (lparam as u32) & 0xFFFF;
                        match ev {
                            WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                                let _ = st.proxy.send_event(Ui::Front);
                            }
                            WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
                            _ => {}
                        }
                        return 0;
                    }
                    WM_COMMAND => {
                        match wparam & 0xFFFF {
                            ID_OPEN => {
                                let _ = st.proxy.send_event(Ui::Front);
                            }
                            ID_QUIT => {
                                let _ = st.proxy.send_event(Ui::Quit);
                            }
                            _ => {}
                        }
                        return 0;
                    }
                    WM_DESTROY => {
                        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                        return 0;
                    }
                    _ => {}
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }

    pub fn mount(proxy: EventLoopProxy<Ui>) -> Option<Handle> {
        unsafe {
            let hinst = GetModuleHandleW(null_mut());
            let cls = wide("FridaeTrayWindow");
            let wc = WndClassW {
                style: 0,
                lpfn_wnd_proc: Some(wnd_proc),
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: hinst,
                h_icon: 0,
                h_cursor: 0,
                hbr_background: 0,
                lpsz_menu_name: null_mut(),
                lpsz_class_name: cls.as_ptr(),
            };
            let _ = RegisterClassW(&wc);
            let title = wide("Fridae Tray");
            let hwnd = CreateWindowExW(0, cls.as_ptr(), title.as_ptr(), 0, 0, 0, 0, 0, 0, 0, hinst, null_mut());
            if hwnd == 0 {
                return None;
            }
            let icon = load_icon();
            let tc = wide("TaskbarCreated");
            let taskbar_msg = RegisterWindowMessageW(tc.as_ptr());
            let state = Box::into_raw(Box::new(State { proxy, taskbar_msg, icon }));
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state as isize);

            let mut nid = make_nid(hwnd, icon);
            if Shell_NotifyIconW(NIM_ADD, &mut nid) == 0 {
                let _ = DestroyWindow(hwnd);
                if icon != 0 {
                    let _ = DestroyIcon(icon);
                }
                let _ = UnregisterClassW(cls.as_ptr(), hinst);
                drop(Box::from_raw(state));
                return None;
            }
            nid.u_version_or_timeout = NOTIFYICON_VERSION_4;
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &mut nid);
            Some(Handle { hwnd, icon, hinst, state })
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod imp {
    use std::ffi::{CString, c_char, c_int, c_uint, c_void};
    use std::fs;
    use std::ptr::{null, null_mut};

    use tao::event_loop::EventLoopProxy;

    use crate::window::Ui;

    const ICON_PNG: &[u8] = include_bytes!("../../ui/fridae-icon.png");

    struct GtkApi {
        _gtk: *mut c_void,
        _gobject: *mut c_void,
        menu_new: unsafe extern "C" fn() -> *mut c_void,
        menu_item_new: unsafe extern "C" fn(*const c_char) -> *mut c_void,
        sep_new: unsafe extern "C" fn() -> *mut c_void,
        menu_append: unsafe extern "C" fn(*mut c_void, *mut c_void),
        widget_show_all: unsafe extern "C" fn(*mut c_void),
        widget_destroy: unsafe extern "C" fn(*mut c_void),
        status_new_file: unsafe extern "C" fn(*const c_char) -> *mut c_void,
        status_set_visible: unsafe extern "C" fn(*mut c_void, c_int),
        status_set_title: unsafe extern "C" fn(*mut c_void, *const c_char),
        status_set_tooltip: unsafe extern "C" fn(*mut c_void, *const c_char),
        menu_popup_at_pointer: unsafe extern "C" fn(*mut c_void, *const c_void),
        signal_connect: unsafe extern "C" fn(
            *mut c_void,
            *const c_char,
            *const c_void,
            *mut c_void,
            *const c_void,
            c_uint,
        ) -> usize,
        object_unref: unsafe extern "C" fn(*mut c_void),
    }

    struct AppIndApi {
        _lib: *mut c_void,
        new: unsafe extern "C" fn(*const c_char, *const c_char, c_int) -> *mut c_void,
        set_icon_theme_path: unsafe extern "C" fn(*mut c_void, *const c_char),
        set_icon_full: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char),
        set_status: unsafe extern "C" fn(*mut c_void, c_int),
        set_menu: unsafe extern "C" fn(*mut c_void, *mut c_void),
        set_title: unsafe extern "C" fn(*mut c_void, *const c_char),
    }

    struct CbData {
        proxy: EventLoopProxy<Ui>,
        menu: *mut c_void,
        popup: unsafe extern "C" fn(*mut c_void, *const c_void),
    }

    enum Kind {
        AppIndicator { ind: *mut c_void, set_status: unsafe extern "C" fn(*mut c_void, c_int) },
        StatusIcon { icon: *mut c_void, set_visible: unsafe extern "C" fn(*mut c_void, c_int) },
    }

    pub struct Handle {
        kind: Kind,
        menu: *mut c_void,
        gtk: GtkApi,
        _ind: Option<AppIndApi>,
        cb: *mut CbData,
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe {
                match self.kind {
                    Kind::AppIndicator { ind, set_status } => {
                        set_status(ind, 0); // APP_INDICATOR_STATUS_PASSIVE
                        (self.gtk.object_unref)(ind);
                    }
                    Kind::StatusIcon { icon, set_visible } => {
                        set_visible(icon, 0);
                        (self.gtk.object_unref)(icon);
                    }
                }
                if !self.menu.is_null() {
                    (self.gtk.widget_destroy)(self.menu);
                }
                drop(Box::from_raw(self.cb));
            }
        }
    }

    unsafe fn sym<T: Copy>(lib: *mut c_void, name: &core::ffi::CStr) -> Option<T> {
        let p = unsafe { libc::dlsym(lib, name.as_ptr()) };
        if p.is_null() {
            None
        } else {
            Some(unsafe { std::mem::transmute_copy(&p) })
        }
    }

    unsafe fn open_any(names: &[&core::ffi::CStr]) -> *mut c_void {
        for n in names {
            let p = unsafe { libc::dlopen(n.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) };
            if !p.is_null() {
                return p;
            }
        }
        null_mut()
    }

    unsafe fn load_gtk() -> Option<GtkApi> {
        let gtk = unsafe { open_any(&[c"libgtk-3.so.0", c"libgtk-3.so"]) };
        let gobject = unsafe { open_any(&[c"libgobject-2.0.so.0", c"libgobject-2.0.so"]) };
        if gtk.is_null() || gobject.is_null() {
            return None;
        }
        unsafe {
            Some(GtkApi {
                _gtk: gtk,
                _gobject: gobject,
                menu_new: sym(gtk, c"gtk_menu_new")?,
                menu_item_new: sym(gtk, c"gtk_menu_item_new_with_label")?,
                sep_new: sym(gtk, c"gtk_separator_menu_item_new")?,
                menu_append: sym(gtk, c"gtk_menu_shell_append")?,
                widget_show_all: sym(gtk, c"gtk_widget_show_all")?,
                widget_destroy: sym(gtk, c"gtk_widget_destroy")?,
                status_new_file: sym(gtk, c"gtk_status_icon_new_from_file")?,
                status_set_visible: sym(gtk, c"gtk_status_icon_set_visible")?,
                status_set_title: sym(gtk, c"gtk_status_icon_set_title")?,
                status_set_tooltip: sym(gtk, c"gtk_status_icon_set_tooltip_text")?,
                menu_popup_at_pointer: sym(gtk, c"gtk_menu_popup_at_pointer")?,
                signal_connect: sym(gobject, c"g_signal_connect_data")?,
                object_unref: sym(gobject, c"g_object_unref")?,
            })
        }
    }

    unsafe fn load_ind() -> Option<AppIndApi> {
        let lib = unsafe {
            open_any(&[
                c"libayatana-appindicator3.so.1",
                c"libayatana-appindicator3.so",
                c"libappindicator3.so.1",
                c"libappindicator3.so",
            ])
        };
        if lib.is_null() {
            return None;
        }
        unsafe {
            Some(AppIndApi {
                _lib: lib,
                new: sym(lib, c"app_indicator_new")?,
                set_icon_theme_path: sym(lib, c"app_indicator_set_icon_theme_path")?,
                set_icon_full: sym(lib, c"app_indicator_set_icon_full")?,
                set_status: sym(lib, c"app_indicator_set_status")?,
                set_menu: sym(lib, c"app_indicator_set_menu")?,
                set_title: sym(lib, c"app_indicator_set_title")?,
            })
        }
    }

    extern "C" fn on_open(_widget: *mut c_void, data: *mut c_void) {
        if !data.is_null() {
            let cb = unsafe { &*(data as *const CbData) };
            let _ = cb.proxy.send_event(Ui::Front);
        }
    }

    extern "C" fn on_quit(_widget: *mut c_void, data: *mut c_void) {
        if !data.is_null() {
            let cb = unsafe { &*(data as *const CbData) };
            let _ = cb.proxy.send_event(Ui::Quit);
        }
    }

    extern "C" fn on_popup(_icon: *mut c_void, _button: c_uint, _time: c_uint, data: *mut c_void) {
        if !data.is_null() {
            let cb = unsafe { &*(data as *const CbData) };
            unsafe { (cb.popup)(cb.menu, null()) };
        }
    }

    fn ensure_icon_files() -> Option<(CString, CString)> {
        let dir = crate::paths::private_dir().join("tray-icon");
        let _ = fs::create_dir_all(&dir);
        let file = dir.join("fridae-tray.png");
        let need_write = fs::metadata(&file).map(|m| m.len() != ICON_PNG.len() as u64).unwrap_or(true);
        if need_write {
            let _ = fs::write(&file, ICON_PNG);
        }
        let dir_c = CString::new(dir.to_string_lossy().as_bytes()).ok()?;
        let file_c = CString::new(file.to_string_lossy().as_bytes()).ok()?;
        Some((dir_c, file_c))
    }

    pub fn mount(proxy: EventLoopProxy<Ui>) -> Option<Handle> {
        let gtk = unsafe { load_gtk() }?;
        let (dir_c, file_c) = ensure_icon_files()?;
        unsafe {
            let menu = (gtk.menu_new)();
            let open_lbl = c"Open Fridae";
            let quit_lbl = c"Quit Fridae";
            let open_item = (gtk.menu_item_new)(open_lbl.as_ptr());
            let sep = (gtk.sep_new)();
            let quit_item = (gtk.menu_item_new)(quit_lbl.as_ptr());
            (gtk.menu_append)(menu, open_item);
            (gtk.menu_append)(menu, sep);
            (gtk.menu_append)(menu, quit_item);
            (gtk.widget_show_all)(menu);

            let cb = Box::into_raw(Box::new(CbData { proxy, menu, popup: gtk.menu_popup_at_pointer }));
            (gtk.signal_connect)(open_item, c"activate".as_ptr(), on_open as *const c_void, cb as *mut c_void, null(), 0);
            (gtk.signal_connect)(quit_item, c"activate".as_ptr(), on_quit as *const c_void, cb as *mut c_void, null(), 0);

            if let Some(ind_api) = load_ind() {
                // category 0 = APP_INDICATOR_CATEGORY_APPLICATION_STATUS
                let ind = (ind_api.new)(c"fridae".as_ptr(), c"fridae-tray".as_ptr(), 0);
                if !ind.is_null() {
                    (ind_api.set_icon_theme_path)(ind, dir_c.as_ptr());
                    (ind_api.set_icon_full)(ind, c"fridae-tray".as_ptr(), c"Fridae".as_ptr());
                    (ind_api.set_title)(ind, c"Fridae".as_ptr());
                    (ind_api.set_menu)(ind, menu);
                    (ind_api.set_status)(ind, 1); // ACTIVE
                    return Some(Handle {
                        kind: Kind::AppIndicator { ind, set_status: ind_api.set_status },
                        menu,
                        gtk,
                        _ind: Some(ind_api),
                        cb,
                    });
                }
            }

            // Without AppIndicator (X11 fallback only; pure Wayland lacks GtkStatusIcon embedding).
            if std::env::var_os("DISPLAY").filter(|v| !v.is_empty()).is_some() {
                let icon = (gtk.status_new_file)(file_c.as_ptr());
                if !icon.is_null() {
                    (gtk.status_set_title)(icon, c"Fridae".as_ptr());
                    (gtk.status_set_tooltip)(icon, c"Fridae".as_ptr());
                    (gtk.signal_connect)(icon, c"activate".as_ptr(), on_open as *const c_void, cb as *mut c_void, null(), 0);
                    (gtk.signal_connect)(icon, c"popup-menu".as_ptr(), on_popup as *const c_void, cb as *mut c_void, null(), 0);
                    (gtk.status_set_visible)(icon, 1);
                    return Some(Handle {
                        kind: Kind::StatusIcon { icon, set_visible: gtk.status_set_visible },
                        menu,
                        gtk,
                        _ind: None,
                        cb,
                    });
                }
            }

            (gtk.widget_destroy)(menu);
            drop(Box::from_raw(cb));
            None
        }
    }
}
