//! What the setup and the uninstaller both need: the places of the current user, the running copy
//! of the program and the person's language. No admin rights.
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

pub const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
/// FSE's choice "Start at log in" and Windows' record of a disabled start entry. Both keys exist
/// only on some systems: they are opened, never created.
pub const FSE: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\GamingConfiguration\Startup\Run");
pub const APPROVED: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
/// The same entry since 1.5.0, so an update replaces it.
pub const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\AxelKeys";
pub const NAME: PCWSTR = w!("Axel Keys");
/// A note in the program folder: "1" or "0", the choice about the start with Windows. The setup
/// writes it, the program applies it at its next start, see `crates/app/src/setup.rs`.
pub const CHOICE: &str = "autostart.txt";
/// The program leaves on this message, see `MSG_QUIT` in `crates/app/src/main.rs`.
const MSG_QUIT: u32 = WM_APP + 12;

/// Libraries asked for by name, by this program or by Windows on its behalf, come from System32:
/// not from the folder the program was started in, which may be Downloads. The first thing `main`
/// does; what is linked directly is covered by `crates/dll_link.rs`.
pub fn system_libraries_only() {
    unsafe {
        let _ = SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
    }
}

pub fn folder() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join(r"Programs\AxelKeys")
}
pub fn target() -> PathBuf {
    folder().join("AxelKeys.exe")
}
pub fn shortcut() -> PathBuf {
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default())
        .join(r"Microsoft\Windows\Start Menu\Programs\Axel Keys.lnk")
}
pub fn same(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// Is `folder()` the one Windows itself names? Only that copy owns the shortcut, the registry
/// entries and is started. A test with another LOCALAPPDATA leaves the person's own alone.
pub fn system() -> bool {
    unsafe {
        let Ok(p) = SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None) else { return false };
        let local = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        same(&folder(), &Path::new(&local).join(r"Programs\AxelKeys"))
    }
}

/// A file of this program may be held for a moment: by the old copy or by an antivirus.
pub fn patiently<T, E>(mut f: impl FnMut() -> Result<T, E>) -> Result<T, E> {
    for _ in 0..40 {
        if let Ok(done) = f() {
            return Ok(done);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    f()
}

pub unsafe fn put(k: HKEY, name: PCWSTR, v: &str) {
    let d: Vec<u8> = v.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    unsafe {
        let _ = RegSetValueExW(k, name, None, REG_SZ, Some(&d));
    }
}

/// Delete our value from a key if the key itself is there; the key and other values stay.
pub unsafe fn remove_value(path: PCWSTR, name: PCWSTR) {
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyW(HKEY_CURRENT_USER, path, &mut k).is_ok() {
            let _ = RegDeleteValueW(k, name);
            let _ = RegCloseKey(k);
        }
    }
}

/// The file a process was started from.
unsafe fn image(process: HANDLE) -> Option<PathBuf> {
    let mut name = [0u16; 1024];
    let mut n = name.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, windows::core::PWSTR(name.as_mut_ptr()), &mut n).ok()?;
    }
    Some(String::from_utf16_lossy(&name[..n as usize]).into())
}

/// Ask the installed copy to save everything and leave; wait until it is gone. One that does not
/// answer is ended, or an update could never replace its file. Other copies are not touched.
pub fn stop_running() {
    let to = target();
    let mut after = None;
    unsafe {
        while let Ok(w) = FindWindowExW(None, after, w!("AxelKeysMain"), None) {
            after = Some(w);
            let mut pid = 0;
            GetWindowThreadProcessId(w, Some(&mut pid));
            if pid == GetCurrentProcessId() {
                continue;
            }
            let rights = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE | PROCESS_TERMINATE;
            let Ok(h) = OpenProcess(rights, false, pid) else { continue };
            if image(h).is_some_and(|p| same(&p, &to)) {
                let _ = PostMessageW(Some(w), MSG_QUIT, WPARAM(0), LPARAM(0));
                if WaitForSingleObject(h, 8000) != WAIT_OBJECT_0 {
                    let _ = TerminateProcess(h, 0);
                    WaitForSingleObject(h, 2000);
                }
                // Its window is gone: start over.
                after = None;
            }
            let _ = CloseHandle(h);
        }
    }
}

/// Where the program keeps the person's settings and words, as in `crates/app/src/store.rs`.
pub fn data() -> PathBuf {
    let base = std::env::var_os("AXELKEYS_DATA").map(PathBuf::from);
    base.unwrap_or_else(|| PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Axel Keys"))
}

/// The language chosen in the program, or the one of Windows.
pub fn russian() -> bool {
    let settings = std::fs::read_to_string(data().join("settings.json")).unwrap_or_default();
    chosen(&settings).unwrap_or_else(|| {
        // Russian, Ukrainian, Belarusian and Kazakh systems start in Russian.
        matches!(unsafe { GetUserDefaultUILanguage() } & 0x3ff, 0x19 | 0x22 | 0x23 | 0x3f)
    })
}

/// `"lang":"Ru"` or `"lang":"En"` in the settings. Anything else follows Windows.
fn chosen(settings: &str) -> Option<bool> {
    let rest = settings.split_once("\"lang\"")?.1.trim_start().strip_prefix(':')?.trim_start();
    if rest.starts_with("\"Ru\"") {
        Some(true)
    } else if rest.starts_with("\"En\"") {
        Some(false)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::HSTRING;

    #[test]
    fn language_of_the_settings_is_read() {
        assert_eq!(super::chosen(r#"{"theme":"Dark","lang":"En"}"#), Some(false));
        assert_eq!(super::chosen("{\n  \"lang\": \"Ru\"\n}"), Some(true));
        assert_eq!(super::chosen(r#"{"lang":"Auto"}"#), None);
        assert_eq!(super::chosen(""), None);
    }

    #[test]
    fn only_our_value_of_an_existing_key_is_removed() {
        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                unsafe {
                    let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&self.0));
                }
            }
        }
        let base = format!(r"Software\AxelKeysTest\RemoveValue-{}", std::process::id());
        let _clean = Cleanup(base.clone());
        let (path, missing) = (HSTRING::from(format!(r"{base}\Run")), HSTRING::from(format!(r"{base}\Missing\Run")));
        let key_exists = |key: &HSTRING| unsafe {
            let mut k = HKEY::default();
            let ok = RegOpenKeyW(HKEY_CURRENT_USER, key, &mut k).is_ok();
            if ok {
                let _ = RegCloseKey(k);
            }
            ok
        };
        let value_exists = |key: &HSTRING, name: PCWSTR| unsafe {
            let mut k = HKEY::default();
            if RegOpenKeyW(HKEY_CURRENT_USER, key, &mut k).is_err() {
                return false;
            }
            let found = RegQueryValueExW(k, name, None, None, None, None).is_ok();
            let _ = RegCloseKey(k);
            found
        };
        unsafe {
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&base));
            let mut k = HKEY::default();
            assert!(RegCreateKeyW(HKEY_CURRENT_USER, &path, &mut k).is_ok());
            assert!(RegSetValueExW(k, NAME, None, REG_BINARY, Some(&[1u8; 12])).is_ok());
            assert!(RegSetValueExW(k, w!("Other"), None, REG_BINARY, Some(&[0u8; 12])).is_ok());
            let _ = RegCloseKey(k);

            remove_value(PCWSTR(path.as_ptr()), NAME);
            assert!(key_exists(&path));
            assert!(!value_exists(&path, NAME));
            assert!(value_exists(&path, w!("Other")));

            remove_value(PCWSTR(missing.as_ptr()), NAME);
            assert!(!key_exists(&missing));
        }
    }
}
