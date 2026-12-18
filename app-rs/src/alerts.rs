//! Desktop alerts: when a chat finishes, or stops to wait for the user, while the window is not the one in front, the
//! system shows a notification (the Mac's Notification Centre, `notify-send` on Linux) and, when the chat needs the
//! user, the Dock icon bounces or the taskbar button flashes. Clicking a Mac notification brings the window forward
//! and opens that chat. The setting `alerts` (on unless switched off) turns them off.

use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicBool, Ordering},
};

use serde_json::{Value, json};

use crate::paths;

/// The setting's key in the settings file: on unless set to false.
pub const KEY: &str = "alerts";

/// Whether the app's window is the one in front (main.rs follows `WindowEvent::Focused`).
pub static FOCUSED: AtomicBool = AtomicBool::new(false);

/// What alerts ask of the window, which only the event loop can do (main.rs hands each to its `Ui`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WindowAsk {
    /// bounce the Dock icon once, or flash the taskbar button
    Attention,
    /// bring the window to the front (a notification was clicked)
    Front,
}

type WindowHook = Box<dyn Fn(WindowAsk) + Send>;
static WINDOW: OnceLock<Mutex<WindowHook>> = OnceLock::new();

/// main.rs: how alerts reach the window.
pub fn set_window(hook: impl Fn(WindowAsk) + Send + 'static) {
    let _ = WINDOW.set(Mutex::new(Box::new(hook)));
}

fn ask_window(what: WindowAsk) {
    if let Some(h) = WINDOW.get() {
        (h.lock().unwrap_or_else(|e| e.into_inner()))(what);
    }
}

/// The Settings switch "Alerts when a chat finishes or needs you": on unless the user turned it off.
pub fn on() -> bool {
    paths::load_config_arc().get(KEY).and_then(Value::as_bool).unwrap_or(true)
}

/// POST /api/alerts {on}: the switch. Answers with the setting as it now is.
pub fn set(body: &Value) -> Value {
    if let Some(on) = body["on"].as_bool() {
        paths::update_config(|cfg| cfg.insert(KEY.into(), json!(on)));
    }
    json!({"ok": true, "alerts": on()})
}

/// How a turn ended, as far as an alert goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// it carries on (autopilot, the night, what the user sent meanwhile): no alert yet
    Going,
    /// the user pressed Stop: they know
    Stopped,
    /// waiting for the user, with what for when it said
    Needs(String),
    /// it stopped on an error
    Failed,
    /// the run is over
    Done,
}

/// A reason short enough to go after "Needs you: " on a notification.
const SHORT: usize = 80;

/// The notification's words for an outcome: None for no alert.
pub fn words(outcome: &Outcome) -> Option<String> {
    match outcome {
        Outcome::Going | Outcome::Stopped => None,
        Outcome::Done => Some("Finished".into()),
        Outcome::Failed => Some("Stopped: something went wrong".into()),
        Outcome::Needs(why) => {
            let why = why.split_whitespace().collect::<Vec<_>>().join(" ");
            let why = why.trim_end_matches('.');
            Some(if why.is_empty() || why.chars().count() > SHORT { "Needs you".into() } else { format!("Needs you: {why}") })
        }
    }
}

/// A turn of chat `chat` (named `name`) ended this way: an alert when it finished or needs the user, the window is not
/// in front and the setting is on.
pub fn turn_ended(chat: &str, name: &str, outcome: &Outcome) {
    let Some(body) = words(outcome) else { return };
    if FOCUSED.load(Ordering::Relaxed) || !on() || cfg!(test) {
        return;
    }
    let title = if name.trim().is_empty() { "fridae" } else { name.trim() };
    notify(title, &body, chat);
    // on Windows the flash is the alert; elsewhere the bounce is for a chat that waits on the user
    if matches!(outcome, Outcome::Needs(_) | Outcome::Failed) || cfg!(windows) {
        ask_window(WindowAsk::Attention);
    }
}

/// POST /api/alert-test: one alert now, whether or not the window is in front, so the user sees what they look like.
pub fn test(chat: &str) -> Value {
    notify("fridae", "This is what an alert looks like", chat);
    ask_window(WindowAsk::Attention);
    json!({"ok": true})
}

/// A notification was clicked: the window comes forward and the page opens the chat.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn clicked(chat: &str) {
    ask_window(WindowAsk::Front);
    if !chat.is_empty() {
        crate::agents::BUS.put("alert_open", json!({"chat": chat}));
    }
}

#[cfg(target_os = "macos")]
fn notify(title: &str, body: &str, chat: &str) {
    mac::notify(title, body, chat);
}

/// Linux: `notify-send`, when the desktop has it.
#[cfg(target_os = "linux")]
fn notify(title: &str, body: &str, _chat: &str) {
    use crate::paths::Start;
    let Some(exe) = paths::which("notify-send") else { return };
    let mut cmd = std::process::Command::new(exe);
    // (`--`: a title that starts with "-" is the title, never an option)
    cmd.args(["-a", "fridae", "--", title, body]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    if let Ok(mut child) = cmd.start() {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

/// Windows: show a native desktop toast via WinRT `ToastNotificationManager` (falling back to a tray balloon
/// on older Windows builds) alongside flashing the taskbar button (`turn_ended`). Title and body are passed via
/// environment variables and XML-escaped so arbitrary chat text never injects PowerShell or toast XML.
#[cfg_attr(not(windows), allow(dead_code))]
fn win_toast_script() -> &'static str {
    concat!(
        "$t = [System.Security.SecurityElement]::Escape($env:FRIDAE_ALERT_TITLE);\n",
        "$b = [System.Security.SecurityElement]::Escape($env:FRIDAE_ALERT_BODY);\n",
        "try {\n",
        "  $null = [Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime];\n",
        "  $null = [Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime];\n",
        "  $xml = New-Object Windows.Data.Xml.Dom.XmlDocument;\n",
        "  $xml.LoadXml(\"<toast><visual><binding template='ToastText02'><text id='1'>$t</text><text id='2'>$b</text></binding></visual></toast>\");\n",
        "  $toast = [Windows.UI.Notifications.ToastNotification]::new($xml);\n",
        "  $appId = '{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe';\n",
        "  [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($appId).Show($toast);\n",
        "} catch {\n",
        "  try {\n",
        "    Add-Type -AssemblyName System.Windows.Forms;\n",
        "    $n = New-Object System.Windows.Forms.NotifyIcon;\n",
        "    $n.Icon = [System.Drawing.SystemIcons]::Information;\n",
        "    $n.Visible = $true;\n",
        "    $n.ShowBalloonTip(5000, $env:FRIDAE_ALERT_TITLE, $env:FRIDAE_ALERT_BODY, [System.Windows.Forms.ToolTipIcon]::Info);\n",
        "    Start-Sleep -Milliseconds 1500;\n",
        "    $n.Dispose();\n",
        "  } catch {}\n",
        "}\n"
    )
}

#[cfg(windows)]
fn notify(title: &str, body: &str, _chat: &str) {
    use crate::paths::Start;
    let (title, body) = (title.to_string(), body.to_string());
    std::thread::spawn(move || {
        let mut cmd = std::process::Command::new("powershell.exe");
        paths::quiet(&mut cmd);
        cmd.args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", win_toast_script()])
            .env("FRIDAE_ALERT_TITLE", &title)
            .env("FRIDAE_ALERT_BODY", &body)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        if let Ok(mut child) = cmd.start() {
            let _ = child.wait();
        }
    });
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn notify(_title: &str, _body: &str, _chat: &str) {}

/// The Mac: UNUserNotificationCenter, spoken to through the Objective-C runtime. Only an app with a bundle identifier
/// may use it (the packaged Fridae.app has one; a copy run from a build folder does not, and gets no notifications).
/// Permission is asked once, the first time an alert would be shown; a "no" is the user's, and alerts then simply
/// do not show. Anything that fails is noted in the log at most.
#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{CStr, CString, c_char};
    use std::sync::Once;

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Bool, NSObject, NSObjectProtocol};
    use objc2::{AnyThread, define_class, msg_send};

    #[link(name = "UserNotifications", kind = "framework")]
    unsafe extern "C" {}

    // UNAuthorizationOptions and UNNotificationPresentationOptions
    const AUTH_SOUND: usize = 1 << 1;
    const AUTH_ALERT: usize = 1 << 2;
    const SHOW_SOUND: usize = 1 << 1;
    const SHOW_LIST: usize = 1 << 3;
    const SHOW_BANNER: usize = 1 << 4;

    define_class!(
        // SAFETY: NSObject has no subclassing requirements, and this class has no Drop
        #[unsafe(super(NSObject))]
        #[name = "FridaeAlertDelegate"]
        struct Delegate;

        impl Delegate {
            /// a notification was clicked
            #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
            fn did_receive(&self, _center: &AnyObject, response: &AnyObject, done: &block2::Block<dyn Fn()>) {
                let chat = unsafe { chat_of(response) };
                super::clicked(&chat);
                done.call(());
            }

            /// a notification while the app is in front (the alert test): shown all the same
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            fn will_present(&self, _center: &AnyObject, _note: &AnyObject, done: &block2::Block<dyn Fn(usize)>) {
                done.call((SHOW_BANNER | SHOW_LIST | SHOW_SOUND,));
            }
        }

        unsafe impl NSObjectProtocol for Delegate {}
    );

    /// The chat id a clicked notification carries in its userInfo.
    unsafe fn chat_of(response: &AnyObject) -> String {
        unsafe {
            let note: *mut AnyObject = msg_send![response, notification];
            let Some(note) = note.as_ref() else { return String::new() };
            let request: *mut AnyObject = msg_send![note, request];
            let Some(request) = request.as_ref() else { return String::new() };
            let content: *mut AnyObject = msg_send![request, content];
            let Some(content) = content.as_ref() else { return String::new() };
            let info: *mut AnyObject = msg_send![content, userInfo];
            let Some(info) = info.as_ref() else { return String::new() };
            let key = ns_string("chat");
            let value: *mut AnyObject = msg_send![info, objectForKey: &*key];
            let Some(value) = value.as_ref() else { return String::new() };
            let p: *const c_char = msg_send![value, UTF8String];
            if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() }
        }
    }

    fn ns_string(s: &str) -> Retained<AnyObject> {
        let c = CString::new(s.replace('\0', "")).unwrap_or_default();
        let cls = AnyClass::get(c"NSString").expect("NSString");
        unsafe { msg_send![cls, stringWithUTF8String: c.as_ptr()] }
    }

    /// Whether this copy of the app may use the notification centre (it has a bundle identifier).
    fn bundled() -> bool {
        let Some(cls) = AnyClass::get(c"NSBundle") else { return false };
        unsafe {
            let bundle: *mut AnyObject = msg_send![cls, mainBundle];
            let Some(bundle) = bundle.as_ref() else { return false };
            let id: *mut AnyObject = msg_send![bundle, bundleIdentifier];
            !id.is_null()
        }
    }

    fn center() -> Option<&'static AnyObject> {
        let cls = AnyClass::get(c"UNUserNotificationCenter")?;
        let c: *mut AnyObject = unsafe { msg_send![cls, currentNotificationCenter] };
        unsafe { c.as_ref() }
    }

    /// The notification itself, handed to the centre.
    fn add(title: &str, body: &str, chat: &str) {
        let Some(center) = center() else { return };
        let (Some(content_cls), Some(sound_cls), Some(request_cls), Some(dict_cls)) =
            (AnyClass::get(c"UNMutableNotificationContent"), AnyClass::get(c"UNNotificationSound"), AnyClass::get(c"UNNotificationRequest"), AnyClass::get(c"NSDictionary"))
        else {
            return;
        };
        unsafe {
            let content: Retained<AnyObject> = msg_send![content_cls, new];
            let _: () = msg_send![&*content, setTitle: &*ns_string(title)];
            let _: () = msg_send![&*content, setBody: &*ns_string(body)];
            let sound: *mut AnyObject = msg_send![sound_cls, defaultSound];
            if let Some(sound) = sound.as_ref() {
                let _: () = msg_send![&*content, setSound: sound];
            }
            let (key, value) = (ns_string("chat"), ns_string(chat));
            let info: *mut AnyObject = msg_send![dict_cls, dictionaryWithObject: &*value, forKey: &*key];
            if let Some(info) = info.as_ref() {
                let _: () = msg_send![&*content, setUserInfo: info];
            }
            let id = ns_string(&format!("fridae-{}", crate::paths::random_hex(8)));
            let none: *mut AnyObject = std::ptr::null_mut();
            let request: *mut AnyObject = msg_send![request_cls, requestWithIdentifier: &*id, content: &*content, trigger: none];
            let Some(request) = request.as_ref() else { return };
            let handler: Option<&block2::Block<dyn Fn(*mut AnyObject)>> = None;
            let _: () = msg_send![center, addNotificationRequest: request, withCompletionHandler: handler];
        }
    }

    static ASKED: Once = Once::new();

    pub fn notify(title: &str, body: &str, chat: &str) {
        if !bundled() {
            eprintln!("alerts: no bundle identifier (not the packaged app), so no notification");
            return;
        }
        let (title, body, chat) = (title.to_string(), body.to_string(), chat.to_string());
        // this runs on the app's own threads, which have no pool of their own: what Cocoa hands back for later
        // release (the sound, the request, the dictionary) is released here, not kept for the app's whole life
        let caught = objc2::rc::autoreleasepool(|_| objc2::exception::catch(std::panic::AssertUnwindSafe(move || {
            let Some(center) = center() else { return };
            let mut first = false;
            ASKED.call_once(|| {
                first = true;
                // the delegate lives as long as the app: the centre keeps only a weak hold on it
                let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(), init] };
                let _: () = unsafe { msg_send![center, setDelegate: &*delegate] };
                std::mem::forget(delegate);
            });
            if !first {
                return add(&title, &body, &chat);
            }
            // the first alert waits for the user's answer to the system's question, then shows when allowed
            let then = RcBlock::new(move |granted: Bool, _error: *mut AnyObject| {
                if granted.as_bool() {
                    let (t, b, c) = (title.clone(), body.clone(), chat.clone());
                    let _ = objc2::exception::catch(std::panic::AssertUnwindSafe(move || add(&t, &b, &c)));
                }
            });
            let _: () = unsafe { msg_send![center, requestAuthorizationWithOptions: AUTH_ALERT | AUTH_SOUND, completionHandler: &*then] };
        })));
        if caught.is_err() {
            eprintln!("alerts: the notification centre refused the notification");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_alert_says_how_the_chat_ended() {
        assert_eq!(words(&Outcome::Done).as_deref(), Some("Finished"));
        assert_eq!(words(&Outcome::Failed).as_deref(), Some("Stopped: something went wrong"));
        assert_eq!(words(&Outcome::Needs("approve the shop UI.".into())).as_deref(), Some("Needs you: approve the shop UI"));
        assert_eq!(words(&Outcome::Needs("".into())).as_deref(), Some("Needs you"));
        assert_eq!(words(&Outcome::Needs("x ".repeat(60))).as_deref(), Some("Needs you"), "a long reason is left out");
        assert_eq!(words(&Outcome::Going), None, "a run that carries on is not over");
        assert_eq!(words(&Outcome::Stopped), None);
    }

    #[test]
    fn windows_toast_script_reads_env_vars_and_escapes_xml() {
        let s = win_toast_script();
        assert!(s.contains("FRIDAE_ALERT_TITLE") && s.contains("FRIDAE_ALERT_BODY"));
        assert!(s.contains("SecurityElement]::Escape"));
        assert!(s.contains("ToastNotificationManager") && s.contains("NotifyIcon"));
    }
}
