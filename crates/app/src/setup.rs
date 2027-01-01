//! Where the program lives for the current Windows user, its start with Windows and what it opens.
//! Installing and removing it are programs of their own: `crates/setup`. The start with Windows is
//! turned on and off only here.
use std::path::{Path, PathBuf};
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
/// The FSE choice "Start at log in". The parent key exists only on Windows with FSE; its presence
/// is how Windows tells FSE is installed.
const GAMING: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\GamingConfiguration");
const FSE: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\GamingConfiguration\Startup\Run");
const APPROVED: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
const NAME: PCWSTR = w!("Axel Keys");

pub fn folder() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join(r"Programs\AxelKeys")
}
pub fn target() -> PathBuf {
    folder().join("AxelKeys.exe")
}
/// Is this very file the installed copy?
pub fn running_installed() -> bool {
    let same = |a: &Path, b: &Path| matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b);
    std::env::current_exe().is_ok_and(|me| same(&me, &target()))
}

unsafe fn put(k: HKEY, name: PCWSTR, v: &str) {
    let d: Vec<u8> = v.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    unsafe {
        let _ = RegSetValueExW(k, name, None, REG_SZ, Some(&d));
    }
}

unsafe fn open(path: PCWSTR) -> Option<HKEY> {
    let mut k = HKEY::default();
    unsafe { RegOpenKeyW(HKEY_CURRENT_USER, path, &mut k).is_ok().then_some(k) }
}

unsafe fn put_dword(k: HKEY, v: u32) {
    unsafe {
        let _ = RegSetValueExW(k, NAME, None, REG_DWORD, Some(&v.to_le_bytes()));
    }
}

/// Set or clear the FSE choice "Start at log in". Without GamingConfiguration the FSE key is
/// never created: its presence is how Windows knows FSE is installed.
unsafe fn set_fse(gaming: PCWSTR, run: PCWSTR, on: bool) {
    unsafe {
        if on {
            let Some(k) = open(gaming) else { return };
            let _ = RegCloseKey(k);
            let mut k = HKEY::default();
            if RegCreateKeyW(HKEY_CURRENT_USER, run, &mut k).is_ok() {
                put_dword(k, 1);
                let _ = RegCloseKey(k);
            }
        } else if let Some(k) = open(run) {
            let _ = RegDeleteValueW(k, NAME);
            let _ = RegCloseKey(k);
        }
    }
}

/// Windows may remember the entry as disabled in StartupApproved: clearing it lets the start work,
/// and forgets an old refusal when the start is turned off.
unsafe fn forget_approved(path: PCWSTR) {
    unsafe {
        if let Some(k) = open(path) {
            let _ = RegDeleteValueW(k, NAME);
            let _ = RegCloseKey(k);
        }
    }
}

/// Give an installed copy that already starts with Windows its FSE entry once. A value chosen in
/// Windows (0, 1 or 2) is left as it is.
unsafe fn migrate_fse(gaming: PCWSTR, run: PCWSTR) -> bool {
    unsafe {
        let Some(k) = open(gaming) else { return false };
        let _ = RegCloseKey(k);
        let mut k = HKEY::default();
        if RegCreateKeyW(HKEY_CURRENT_USER, run, &mut k).is_err() {
            return false;
        }
        let missing = RegQueryValueExW(k, NAME, None, None, None, None).is_err();
        if missing {
            put_dword(k, 1);
        }
        let _ = RegCloseKey(k);
        missing
    }
}

pub fn autostart() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, NAME, RRF_RT_REG_SZ, None, None, None).is_ok() }
}
pub fn set_autostart(on: bool) {
    unsafe {
        let mut k = HKEY::default();
        if RegCreateKeyW(HKEY_CURRENT_USER, RUN, &mut k).is_ok() {
            if on {
                put(k, NAME, &format!("\"{}\"", target().display()));
            } else {
                let _ = RegDeleteValueW(k, NAME);
            }
            let _ = RegCloseKey(k);
        }
        set_fse(GAMING, FSE, on);
        forget_approved(APPROVED);
    }
}

/// Do what was chosen in the setup. It leaves a note next to the program, which is read once; an
/// installed copy without one keeps things as they are, but gets the FSE entry when it already
/// starts with Windows.
pub fn apply_autostart() {
    if !running_installed() {
        return;
    }
    match take_choice(&folder()) {
        Some(on) => set_autostart(on),
        None if autostart() => unsafe {
            let _ = migrate_fse(GAMING, FSE);
        },
        None => {}
    }
}
fn take_choice(folder: &Path) -> Option<bool> {
    let note = folder.join("autostart.txt");
    let choice = String::from_utf8(crate::store::read_capped(&note, 16)?).ok()?;
    let _ = std::fs::remove_file(note);
    match choice.trim() {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}

pub fn open_folder(p: &Path) {
    let _ = std::fs::create_dir_all(p);
    unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(p), None, None, SW_SHOWNORMAL);
    }
}

/// The author's channel. The browser or Telegram opens it, not the program itself.
pub const CHANNEL: &str = "https://t.me/AxelTech9";
pub fn open_channel() {
    open_url(CHANNEL);
}
pub fn open_url(url: &str) {
    unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(url), None, None, SW_SHOWNORMAL);
    }
}

/// Memory that belongs to this process alone, in megabytes.
pub fn memory_mb() -> u64 {
    unsafe {
        let mut m =
            PROCESS_MEMORY_COUNTERS_EX { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
        let _ = GetProcessMemoryInfo(GetCurrentProcess(), &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, m.cb);
        m.WorkingSetSize as u64 >> 20
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key under HKCU\Software\AxelKeysTest, with its subtree, removed even when a test fails.
    struct TestKey(String);
    impl TestKey {
        fn new(name: &str) -> Self {
            let me = Self(format!(r"Software\AxelKeysTest\{name}-{}", std::process::id()));
            unsafe {
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&me.0));
            }
            me
        }
        fn wide(&self) -> HSTRING {
            HSTRING::from(&self.0)
        }
        fn sub(&self, tail: &str) -> HSTRING {
            HSTRING::from(format!(r"{}\{tail}", self.0))
        }
    }
    impl Drop for TestKey {
        fn drop(&mut self) {
            unsafe {
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&self.0));
            }
        }
    }

    fn key_exists(key: &HSTRING) -> bool {
        unsafe {
            let mut k = HKEY::default();
            let ok = RegOpenKeyW(HKEY_CURRENT_USER, key, &mut k).is_ok();
            if ok {
                let _ = RegCloseKey(k);
            }
            ok
        }
    }

    fn value_exists(key: &HSTRING, name: PCWSTR) -> bool {
        unsafe {
            let mut k = HKEY::default();
            if RegOpenKeyW(HKEY_CURRENT_USER, key, &mut k).is_err() {
                return false;
            }
            let found = RegQueryValueExW(k, name, None, None, None, None).is_ok();
            let _ = RegCloseKey(k);
            found
        }
    }

    fn dword(key: &HSTRING, name: PCWSTR) -> Option<u32> {
        let mut v = 0u32;
        let mut n = 4u32;
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key,
                name,
                RRF_RT_REG_DWORD,
                None,
                Some(&mut v as *mut _ as _),
                Some(&mut n),
            )
            .is_ok()
            .then_some(v)
        }
    }

    fn set_dword(key: &HSTRING, name: PCWSTR, v: u32) {
        set_value(key, name, REG_DWORD, &v.to_le_bytes());
    }

    fn set_value(key: &HSTRING, name: PCWSTR, kind: REG_VALUE_TYPE, data: &[u8]) {
        unsafe {
            let mut k = HKEY::default();
            assert!(RegCreateKeyW(HKEY_CURRENT_USER, key, &mut k).is_ok());
            assert!(RegSetValueExW(k, name, None, kind, Some(data)).is_ok());
            let _ = RegCloseKey(k);
        }
    }

    #[test]
    fn the_choice_of_the_setup_is_read_once() {
        let folder = std::env::temp_dir().join(format!("axelkeys-choice-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for (text, choice) in [("1", Some(true)), ("0", Some(false)), ("", None)] {
            std::fs::write(folder.join("autostart.txt"), text).unwrap();
            assert_eq!(super::take_choice(&folder), choice);
            assert_eq!(super::take_choice(&folder), None);
        }
        std::fs::remove_dir(folder).unwrap();
    }

    #[test]
    fn fse_is_not_created_without_gaming_configuration() {
        let base = TestKey::new("FseAbsent");
        let (gaming, run) = (base.wide(), base.sub(r"Startup\Run"));
        unsafe {
            set_fse(PCWSTR(gaming.as_ptr()), PCWSTR(run.as_ptr()), true);
            assert!(!key_exists(&gaming));
            assert!(!key_exists(&run));
            assert!(!migrate_fse(PCWSTR(gaming.as_ptr()), PCWSTR(run.as_ptr())));
            assert!(!key_exists(&gaming));
        }
    }

    #[test]
    fn fse_start_is_set_when_gaming_configuration_exists() {
        let base = TestKey::new("FseOn");
        let (gaming, run) = (base.wide(), base.sub(r"Startup\Run"));
        set_dword(&gaming, w!("Other"), 7);
        unsafe {
            set_fse(PCWSTR(gaming.as_ptr()), PCWSTR(run.as_ptr()), true);
        }
        assert!(key_exists(&run));
        assert_eq!(dword(&run, NAME), Some(1));
        assert_eq!(dword(&gaming, w!("Other")), Some(7));
    }

    #[test]
    fn fse_off_removes_only_our_value() {
        let base = TestKey::new("FseOff");
        let (gaming, run) = (base.wide(), base.sub(r"Startup\Run"));
        set_dword(&run, NAME, 1);
        set_dword(&run, w!("Other"), 2);
        unsafe {
            set_fse(PCWSTR(gaming.as_ptr()), PCWSTR(run.as_ptr()), false);
        }
        assert!(key_exists(&run));
        assert!(!value_exists(&run, NAME));
        assert_eq!(dword(&run, w!("Other")), Some(2));
    }

    #[test]
    fn migration_sets_only_a_missing_fse_value() {
        let base = TestKey::new("FseMigrate");
        let (gaming, run) = (base.wide(), base.sub(r"Startup\Run"));
        set_dword(&gaming, w!("Other"), 7);
        unsafe {
            assert!(migrate_fse(PCWSTR(gaming.as_ptr()), PCWSTR(run.as_ptr())));
        }
        assert_eq!(dword(&run, NAME), Some(1));
        for v in [0u32, 2, 1] {
            set_dword(&run, NAME, v);
            unsafe {
                assert!(!migrate_fse(PCWSTR(gaming.as_ptr()), PCWSTR(run.as_ptr())));
            }
            assert_eq!(dword(&run, NAME), Some(v));
        }
    }

    #[test]
    fn startup_approved_forgets_only_our_value() {
        let base = TestKey::new("Approved");
        let approved = base.wide();
        let disabled = [3u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        set_value(&approved, NAME, REG_BINARY, &disabled);
        set_value(&approved, w!("Other"), REG_BINARY, &disabled);
        unsafe {
            forget_approved(PCWSTR(approved.as_ptr()));
        }
        assert!(key_exists(&approved));
        assert!(!value_exists(&approved, NAME));
        assert!(value_exists(&approved, w!("Other")));
    }
}
