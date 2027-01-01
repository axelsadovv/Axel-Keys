//! Installing and updating: the files come out of the resources of the setup and are written into
//! the folder of the current user. No finished program is copied or changed.
use crate::system::{self, patiently, put};
use crate::tr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
use windows::core::{HSTRING, Interface, PCWSTR, w};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const STAMP: &str = env!("MODEL_STAMP");
const DATA: PCWSTR = PCWSTR(10 as _); // RT_RCDATA

#[path = "../../model_stamp.rs"]
mod model_stamp;

fn model_size() -> u64 {
    env!("MODEL_SIZE").parse().unwrap_or(0)
}
/// Every model lies under a name of its own: the old program keeps its model until it is replaced.
fn model(folder: &Path) -> PathBuf {
    folder.join(format!("model-{STAMP}.bin"))
}
pub fn installed() -> bool {
    system::target().exists()
}

/// The person's choice: one the program has yet to apply, or else whether it starts with Windows.
pub fn autostart() -> bool {
    let set = || unsafe {
        RegGetValueW(HKEY_CURRENT_USER, system::RUN, system::NAME, RRF_RT_REG_SZ, None, None, None).is_ok()
    };
    noted(&system::folder()).unwrap_or_else(set)
}
/// The setup does not turn the start with Windows on or off itself: it tells the program.
fn note(folder: &Path, on: bool) -> std::io::Result<()> {
    std::fs::write(folder.join(system::CHOICE), if on { "1" } else { "0" })
}
fn noted(folder: &Path) -> Option<bool> {
    match std::fs::read_to_string(folder.join(system::CHOICE)).ok()?.trim() {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}

/// Whether a copy of the program runs now.
pub fn running() -> bool {
    unsafe { FindWindowW(w!("AxelKeysMain"), None).is_ok() }
}

pub fn start(arg: Option<&str>) {
    if system::system() {
        // Not in the folder the setup was run from.
        let _ = std::process::Command::new(system::target()).current_dir(system::folder()).args(arg).spawn();
    }
}

fn damaged() -> String {
    tr("файл повреждён, скачайте его заново", "the file is damaged, download it again").into()
}

#[derive(Clone, PartialEq, Debug)]
pub enum Progress {
    Idle,
    Working,
    Done,
    Failed(String),
}
static STATE: Mutex<Progress> = Mutex::new(Progress::Idle);
pub fn progress() -> Progress {
    STATE.lock().map(|s| s.clone()).unwrap_or(Progress::Idle)
}
fn set(p: Progress) {
    if let Ok(mut s) = STATE.lock() {
        *s = p;
    }
}

static WORK: Mutex<Option<std::thread::JoinHandle<()>>> = Mutex::new(None);

pub fn install_in_background(autostart: bool) {
    set(Progress::Working);
    let work = std::thread::spawn(move || {
        set(match install(autostart) {
            Ok(()) => Progress::Done,
            Err(e) => Progress::Failed(e),
        });
    });
    if let Ok(mut w) = WORK.lock() {
        *w = Some(work);
    }
}

/// A window closed in the middle must not leave half of an installation.
pub fn finish() {
    let work = WORK.lock().ok().and_then(|mut w| w.take());
    if let Some(work) = work {
        let _ = work.join();
    }
}

fn resource(name: PCWSTR) -> Option<&'static [u8]> {
    unsafe {
        let found = FindResourceW(None, name, DATA);
        if found.is_invalid() {
            return None;
        }
        let at = LockResource(LoadResource(None, found).ok()?) as *const u8;
        (!at.is_null()).then(|| std::slice::from_raw_parts(at, SizeofResource(None, found) as usize))
    }
}

fn unpack(name: PCWSTR) -> Result<Vec<u8>, String> {
    let mut packed = resource(name).ok_or_else(damaged)?;
    let mut data = Vec::new();
    lzma_rs::xz_decompress(&mut packed, &mut data).map_err(|_| damaged())?;
    Ok(data)
}

fn right(data: &[u8]) -> bool {
    data.len() as u64 == model_size() && format!("{:016x}", model_stamp::stamp(data)) == STAMP
}

/// The model is large: it is left alone when the right one is there already.
fn unpack_model(folder: &Path) -> Result<(), String> {
    let to = model(folder);
    if std::fs::read(&to).is_ok_and(|d| right(&d)) {
        return Ok(());
    }
    let data = unpack(w!("MODEL"))?;
    if !right(&data) {
        return Err(damaged());
    }
    let new = folder.join("model.new");
    std::fs::write(&new, &data).and_then(|_| patiently(|| std::fs::rename(&new, &to))).map_err(|e| e.to_string())
}

/// Models of other versions are not needed any more, nor the encrypted ones (`.axk`) of 1.7.3 and 1.7.4.
fn sweep(folder: &Path) {
    let mine = model(folder);
    for f in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        if name.starts_with("model-") && (name.ends_with(".bin") || name.ends_with(".axk")) && f.path() != mine {
            let _ = patiently(|| std::fs::remove_file(f.path()));
        }
    }
}

/// The version written in a program file.
fn version_of(file: &Path) -> Option<[u16; 3]> {
    let file = HSTRING::from(file);
    unsafe {
        let n = GetFileVersionInfoSizeW(&file, None);
        let mut data = vec![0u8; n as usize];
        GetFileVersionInfoW(&file, None, n, data.as_mut_ptr() as _).ok()?;
        let (mut at, mut len) = (std::ptr::null_mut(), 0);
        VerQueryValueW(data.as_ptr() as _, w!("\\"), &mut at, &mut len).ok().ok()?;
        if (len as usize) < size_of::<VS_FIXEDFILEINFO>() {
            return None;
        }
        let v = std::ptr::read_unaligned(at as *const VS_FIXEDFILEINFO);
        Some([(v.dwFileVersionMS >> 16) as u16, v.dwFileVersionMS as u16, (v.dwFileVersionLS >> 16) as u16])
    }
}

/// An older setup does not take a newer installation back: it would bring back what has been
/// closed since. To go back on purpose, the program is removed first.
fn newer_than_this(installed: Option<[u16; 3]>) -> bool {
    let mut ours = VERSION.split('.').map(|n| n.parse().unwrap_or(0));
    installed.is_some_and(|v| v > std::array::from_fn(|_| ours.next().unwrap_or(0)))
}

pub fn install(auto: bool) -> Result<(), String> {
    let text = |e: std::io::Error| e.to_string();
    let (folder, to) = (system::folder(), system::target());
    let prior = version_of(&to);
    if newer_than_this(prior) {
        return Err(tr("уже установлена более новая версия", "a newer version is already installed").into());
    }
    std::fs::create_dir_all(&folder).map_err(text)?;
    // Everything is made ready before the old copy is asked to leave. The program is the last to
    // be put in place, so a failure on the way leaves a program that still finds its files.
    let files = [
        (w!("KEYS"), "keys.new", "keys.bin"),
        (w!("TEXTS"), "texts.new", "texts.bin"),
        (w!("UNINSTALL"), "Uninstall.new", "Uninstall.exe"),
        (w!("APP"), "AxelKeys.new", "AxelKeys.exe"),
    ];
    unpack_model(&folder)?;
    for (name, new, _) in files {
        let data = unpack(name)?;
        patiently(|| std::fs::write(folder.join(new), &data)).map_err(text)?;
    }

    system::stop_running();
    for (_, new, name) in files {
        patiently(|| std::fs::rename(folder.join(new), folder.join(name))).map_err(text)?;
    }
    sweep(&folder);
    // Left by the setup of 1.5.2.
    let _ = std::fs::remove_dir(folder.join("stage"));
    // The program says once that it was updated.
    if prior.is_some() && prior < version_of(&to) {
        let _ = std::fs::write(folder.join("upgrade.txt"), VERSION);
    }
    note(&folder, auto).map_err(text)?;
    if !system::system() {
        return Ok(());
    }
    link(&to, &system::shortcut()).map_err(|e| e.message())?;
    let bytes: u64 = files
        .iter()
        .map(|f| folder.join(f.2))
        .chain([model(&folder)])
        .map(|f| f.metadata().map_or(0, |m| m.len()))
        .sum();
    register(system::UNINSTALL, &folder, (bytes / 1024) as u32).map_err(|e| e.message())
}

/// The entry in "Apps & features".
fn register(key: &str, folder: &Path, kib: u32) -> windows::core::Result<()> {
    let exe = folder.join("AxelKeys.exe").display().to_string();
    let remove = folder.join("Uninstall.exe").display().to_string();
    unsafe {
        let mut k = HKEY::default();
        RegCreateKeyW(HKEY_CURRENT_USER, &HSTRING::from(key), &mut k).ok()?;
        put(k, w!("DisplayName"), "Axel Keys");
        put(k, w!("DisplayVersion"), VERSION);
        put(k, w!("Publisher"), "Axel");
        put(k, w!("DisplayIcon"), &exe);
        put(k, w!("InstallLocation"), &folder.display().to_string());
        put(k, w!("UninstallString"), &format!("\"{remove}\""));
        put(k, w!("QuietUninstallString"), &format!("\"{remove}\" --quiet"));
        for (n, v) in [(w!("NoModify"), 1u32), (w!("NoRepair"), 1), (w!("EstimatedSize"), kib)] {
            let _ = RegSetValueExW(k, n, None, REG_DWORD, Some(&v.to_le_bytes()));
        }
        let _ = RegCloseKey(k);
    }
    Ok(())
}

fn link(exe: &Path, at: &Path) -> windows::core::Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        l.SetPath(&HSTRING::from(exe))?;
        l.SetArguments(w!("--open"))?;
        if let Some(folder) = exe.parent() {
            l.SetWorkingDirectory(&HSTRING::from(folder))?;
        }
        l.SetDescription(system::NAME)?;
        l.cast::<IPersistFile>()?.Save(&HSTRING::from(at), true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_newer_installation_is_left_alone() {
        let mine = env!("CARGO_PKG_VERSION");
        let mut n = mine.split('.').map(|n| n.parse::<u16>().unwrap());
        let [a, b, c]: [u16; 3] = std::array::from_fn(|_| n.next().unwrap());
        assert!(!newer_than_this(None) && !newer_than_this(Some([a, b, c])));
        assert!(!newer_than_this(Some([a, b - 1, c + 9])) && !newer_than_this(Some([1, 5, 0])));
        assert!(newer_than_this(Some([a, b, c + 1])) && newer_than_this(Some([a, b + 1, 0])));
    }

    #[test]
    fn choice_is_noted_for_the_program() {
        let folder = std::env::temp_dir().join(format!("axelkeys-note-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(noted(&folder), None);
        for on in [true, false] {
            note(&folder, on).unwrap();
            assert_eq!(noted(&folder), Some(on));
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Under a key and a folder of its own: the person's entries stay as they are.
    #[test]
    fn entry_and_shortcut_are_written() {
        const KEY: &str = r"Software\AxelKeysTest\Uninstall";
        let folder = std::env::temp_dir().join(format!("axelkeys-setup-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        register(KEY, &folder, 7).unwrap();
        let read = |name: PCWSTR| unsafe {
            let mut data = [0u16; 512];
            let mut n = 1024u32;
            let to = Some(data.as_mut_ptr() as _);
            RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(KEY), name, RRF_RT_REG_SZ, None, to, Some(&mut n))
                .ok()
                .unwrap();
            String::from_utf16_lossy(&data[..n as usize / 2 - 1])
        };
        assert_eq!(read(w!("DisplayVersion")), VERSION);
        assert!(read(w!("DisplayIcon")).ends_with("AxelKeys.exe"));
        assert!(read(w!("UninstallString")).ends_with("Uninstall.exe\""));
        assert!(read(w!("QuietUninstallString")).ends_with("Uninstall.exe\" --quiet"));
        unsafe {
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, w!(r"Software\AxelKeysTest"));
        }
        let to = folder.join("a.lnk");
        link(&std::env::current_exe().unwrap(), &to).unwrap();
        assert!(to.metadata().unwrap().len() > 0);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
