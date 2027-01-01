//! Where the program lives for the current Windows user, its start with Windows and what it opens.
//! Installing and removing it are programs of their own: `crates/setup`. The start with Windows is
//! turned on and off only here.
use std::path::{Path, PathBuf};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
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
    }
}

/// Do what was chosen in the setup. It leaves a note next to the program, which is read once; an
/// installed copy without one keeps things as they are.
pub fn apply_autostart() {
    if running_installed()
        && let Some(on) = take_choice(&folder())
    {
        set_autostart(on);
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
    open_away(HSTRING::from(p));
}

/// The author's channel. The browser or Telegram opens it, not the program itself.
pub const CHANNEL: &str = "https://t.me/AxelTech9";
pub fn open_channel() {
    open_url(CHANNEL);
}
pub fn open_url(url: &str) {
    open_away(HSTRING::from(url));
}

/// Windows answers only when the other program has started, which can take seconds: the window
/// does not wait for that.
fn open_away(what: HSTRING) {
    let _ = std::thread::Builder::new().name("open".into()).spawn(move || unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        ShellExecuteW(None, w!("open"), &what, None, None, SW_SHOWNORMAL);
        if com.is_ok() {
            CoUninitialize();
        }
    });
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
}
