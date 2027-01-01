//! `AxelKeysSetup.exe`: one downloadable file with the finished program, its uninstaller, the
//! model, the sounds and the texts inside as compressed resources. It writes them into place for
//! the current user and is gone. `prep installer` builds it.
#![cfg_attr(not(test), windows_subsystem = "windows")]

// The window looks as the program does: these are the program's own files, which use more of
// themselves there than here.
#[allow(dead_code)]
#[path = "../../app/src/areas.rs"]
mod areas;
#[allow(dead_code)]
#[path = "../../app/src/backdrop.rs"]
mod backdrop;
#[allow(dead_code)]
#[path = "../../app/src/gfx.rs"]
mod gfx;
#[allow(dead_code)]
#[path = "../../app/src/paint.rs"]
mod paint;
#[allow(dead_code)]
#[path = "../../app/src/skin.rs"]
mod skin;
#[allow(dead_code)]
#[path = "../../app/src/text.rs"]
mod text;
#[allow(dead_code)]
#[path = "../../app/src/ui.rs"]
mod ui;

mod install;
// The uninstaller uses more of this file than the setup does.
#[allow(dead_code)]
mod system;
mod window;

/// What the files above ask of the program they usually live in.
mod model {
    use std::path::Path;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::Storage::FileSystem::*;
    use windows::Win32::System::Memory::*;
    use windows::core::{HSTRING, PCWSTR};

    /// A file as memory, for the fonts of Windows.
    pub fn map(path: &Path) -> Option<&'static [u8]> {
        unsafe {
            let access = FILE_GENERIC_READ.0;
            let share = FILE_SHARE_READ | FILE_SHARE_DELETE;
            let name = HSTRING::from(path);
            let f = CreateFileW(&name, access, share, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None).ok()?;
            let mut size = 0;
            let whole = GetFileSizeEx(f, &mut size).ok().filter(|_| size > 0);
            let view = whole.and_then(|_| {
                let m = CreateFileMappingW(f, None, PAGE_READONLY, 0, 0, PCWSTR::null()).ok()?;
                let v = MapViewOfFile(m, FILE_MAP_READ, 0, 0, 0);
                let _ = CloseHandle(m);
                (!v.Value.is_null()).then_some(v.Value as *const u8)
            });
            let _ = CloseHandle(f);
            Some(std::slice::from_raw_parts(view?, size as usize))
        }
    }
}
mod store {
    pub use crate::system::data as dir;
    pub fn read_capped(path: &std::path::Path, most: u64) -> Option<Vec<u8>> {
        (std::fs::metadata(path).ok()?.len() <= most).then(|| std::fs::read(path).ok())?
    }
}

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, w};

static RU: AtomicBool = AtomicBool::new(true);
pub fn tr(ru: &'static str, en: &'static str) -> &'static str {
    if RU.load(Relaxed) { ru } else { en }
}

fn main() {
    system::system_libraries_only();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |a: &str| args.iter().any(|x| x == a);
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    RU.store(system::russian(), Relaxed);
    // How an installed program updates itself, since 1.5.0.
    if has("--install") {
        let r = install::install(!has("--no-autostart"));
        // After an update the program goes on by itself, and even if it failed the old one does.
        // One that was never closed still runs: a second start would only open its window.
        if has("--start") && (r.is_ok() || !install::running()) {
            install::start(has("--updates").then_some("--updates"));
        }
        std::process::exit(r.is_err() as i32);
    }
    if window::run() {
        return;
    }
    // No graphics to draw with: one plain question does the same.
    let ask = tr("Установить Axel Keys?", "Install Axel Keys?");
    let yes = unsafe { MessageBoxW(None, &HSTRING::from(ask), w!("Axel Keys"), MB_OKCANCEL | MB_ICONQUESTION) };
    if yes == IDOK {
        match install::install(!install::installed() || install::autostart()) {
            Ok(()) => install::start(Some("--open")),
            Err(why) => {
                let say = format!("{} {why}", tr("Не удалось установить:", "Could not install:"));
                unsafe { MessageBoxW(None, &HSTRING::from(say), w!("Axel Keys"), MB_OK | MB_ICONERROR) };
            }
        }
    }
}
