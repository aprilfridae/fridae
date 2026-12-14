//! The entry Fridae-Setup.exe (packaging/windows/Fridae.iss) leaves in Windows' Settings → Apps.
//!
//! An installed Fridae updates itself by copying the new version over its own folder (splash.rs), which the
//! installer never hears about: its entry would go on naming the version it installed. So each start of an
//! installed copy writes its own version there, and only when the entry is for the very folder it runs from (a
//! copy unzipped somewhere else leaves the installed one's entry alone).

use std::path::Path;

/// The installer's AppId (Fridae.iss). Inno Setup files its uninstall entry under `<AppId>_is1`.
pub const APP_ID: &str = "{2DC0D2D7-5B8A-4761-9DFB-9FC554047217}";

/// Whether the entry's InstallLocation names `install` (Inno Setup writes it with a trailing backslash; letters'
/// case never matters in a Windows path).
pub fn same_place(location: &str, install: &Path) -> bool {
    let norm = |s: &str| s.trim().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    let here = install.to_string_lossy();
    let here = here.strip_prefix(r"\\?\").unwrap_or(&here);
    !norm(location).is_empty() && norm(location) == norm(here)
}

/// Put `version` in the installed entry's DisplayVersion when the entry is for `install`. Quiet when there is no
/// entry (a copy that was unzipped, not installed) or the registry says no.
#[cfg(windows)]
pub fn note_version(install: &Path, version: &str) {
    #[link(name = "advapi32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn RegOpenKeyExW(key: isize, sub: *const u16, options: u32, access: u32, out: *mut isize) -> u32;
        fn RegQueryValueExW(key: isize, name: *const u16, reserved: *const u32, kind: *mut u32, data: *mut u8, size: *mut u32) -> u32;
        fn RegSetValueExW(key: isize, name: *const u16, reserved: u32, kind: u32, data: *const u8, size: u32) -> u32;
        fn RegCloseKey(key: isize) -> u32;
    }
    const HKEY_CURRENT_USER: isize = -2147483647; // 0x80000001, sign-extended as Windows does
    const KEY_QUERY_VALUE: u32 = 1;
    const KEY_SET_VALUE: u32 = 2;
    const REG_SZ: u32 = 1;
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }
    if version.is_empty() {
        return;
    }
    let sub = wide(&format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{APP_ID}_is1"));
    let mut key: isize = 0;
    // SAFETY: `sub` is a NUL-terminated UTF-16 string that outlives the call; `key` is written only on success.
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_QUERY_VALUE | KEY_SET_VALUE, &mut key) } != 0 {
        return;
    }
    let read = |name: &str| -> Option<String> {
        let name = wide(name);
        let (mut kind, mut size) = (0u32, 0u32);
        // SAFETY: a size query (no buffer); `name` is NUL-terminated and lives across the call.
        if unsafe { RegQueryValueExW(key, name.as_ptr(), std::ptr::null(), &mut kind, std::ptr::null_mut(), &mut size) } != 0 || kind != REG_SZ || size > 64 * 1024 {
            return None;
        }
        let mut buf = vec![0u16; (size as usize).div_ceil(2) + 1];
        let mut room = (buf.len() * 2) as u32;
        // SAFETY: `buf` holds `room` bytes, which is at least the size the first call reported.
        if unsafe { RegQueryValueExW(key, name.as_ptr(), std::ptr::null(), &mut kind, buf.as_mut_ptr().cast(), &mut room) } != 0 || kind != REG_SZ {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..end]))
    };
    if read("InstallLocation").is_some_and(|l| same_place(&l, install)) && read("DisplayVersion").as_deref() != Some(version) {
        let (name, value) = (wide("DisplayVersion"), wide(version));
        // SAFETY: `value` is a NUL-terminated UTF-16 string of exactly the byte length given, as REG_SZ wants.
        unsafe { RegSetValueExW(key, name.as_ptr(), 0, REG_SZ, value.as_ptr().cast(), (value.len() * 2) as u32) };
    }
    // SAFETY: `key` was opened above and is closed once.
    unsafe { RegCloseKey(key) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entry_is_for_this_folder_only() {
        let here = Path::new(r"C:\Users\River\AppData\Local\Programs\Fridae");
        assert!(same_place(r"C:\Users\River\AppData\Local\Programs\Fridae\", here), "Inno Setup's trailing backslash");
        assert!(same_place(r"c:\users\river\appdata\local\programs\fridae", here), "letters' case");
        assert!(same_place(r"C:\Users\River\AppData\Local\Programs\Fridae", Path::new(r"\\?\C:\Users\River\AppData\Local\Programs\Fridae")), "a verbatim path");
        assert!(!same_place(r"C:\Users\River\Downloads\Fridae\", here), "a copy unzipped elsewhere");
        assert!(!same_place(r"C:\Users\River\AppData\Local\Programs\Fridae Old\", here));
        assert!(!same_place("", here) && !same_place(r"\", here), "an empty location names nothing");
    }

    #[test]
    fn the_installer_files_its_entry_under_this_app_id() {
        let iss = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../packaging/windows/Fridae.iss")).expect("packaging/windows/Fridae.iss");
        // Inno Setup writes a literal { as {{
        assert!(iss.contains(&format!("AppId={{{APP_ID}")), "Fridae.iss's AppId must stay {APP_ID}");
    }
}
